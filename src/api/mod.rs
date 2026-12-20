pub mod errors;
pub mod events;
pub mod exec;
pub mod health;
pub mod hygiene;
pub mod logs;
pub mod mutations;
pub mod nodes;
pub mod resources;
pub mod status;
pub mod workloads;

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use axum::{
    extract::{Request, State},
    http::{header, HeaderValue, StatusCode, Uri},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use rust_embed::RustEmbed;
use tokio::sync::{broadcast, mpsc, watch, RwLock};
use tower_http::compression::CompressionLayer;

use crate::{
    k8s::ClusterConnectionInfo,
    metrics::MetricsRegistry,
    models::{
        AutoRemediationPolicy, IncidentSilence, MetricSamplePoint, MetricsHistorySnapshot,
        MonitorSnapshot, MutationAuditEntry, MutationPolicy, RemediationPolicy, RemediationRecord,
    },
};

#[derive(RustEmbed)]
#[folder = "web/dist"]
struct WebAssets;

pub type ClientState = kube::Client;

const MAX_METRIC_POINTS: usize = 30;

/// In-memory ring buffer storing recent CPU/RAM samples per Node and Pod.
#[derive(Debug, Default)]
pub struct MetricsHistoryStore {
    pub nodes: HashMap<String, VecDeque<MetricSamplePoint>>,
    pub pods: HashMap<String, VecDeque<MetricSamplePoint>>,
}

impl MetricsHistoryStore {
    pub fn record_snapshot(&mut self, snap: &MonitorSnapshot, timestamp: &str) {
        let mut active_nodes = std::collections::HashSet::new();
        for node in &snap.nodes {
            active_nodes.insert(node.name.clone());
            if let (Some(cpu_s), Some(mem_s)) = (node.cpu_usage.as_deref(), node.memory_usage.as_deref()) {
                let cpu = parse_cpu_millicores(cpu_s);
                let mem = parse_memory_bytes(mem_s);
                let buf = self.nodes.entry(node.name.clone()).or_default();
                buf.push_back(MetricSamplePoint {
                    timestamp: timestamp.to_string(),
                    cpu_millicores: cpu,
                    memory_bytes: mem,
                });
                while buf.len() > MAX_METRIC_POINTS {
                    buf.pop_front();
                }
            }
        }
        self.nodes.retain(|k, _| active_nodes.contains(k));

        let mut active_pods = std::collections::HashSet::new();
        for pod in &snap.pods {
            let key = format!("{}/{}", pod.namespace, pod.name);
            active_pods.insert(key.clone());
            if let (Some(cpu_s), Some(mem_s)) = (pod.cpu_usage.as_deref(), pod.memory_usage.as_deref()) {
                let cpu = parse_cpu_millicores(cpu_s);
                let mem = parse_memory_bytes(mem_s);
                let buf = self.pods.entry(key).or_default();
                buf.push_back(MetricSamplePoint {
                    timestamp: timestamp.to_string(),
                    cpu_millicores: cpu,
                    memory_bytes: mem,
                });
                while buf.len() > MAX_METRIC_POINTS {
                    buf.pop_front();
                }
            }
        }
        self.pods.retain(|k, _| active_pods.contains(k));
    }

    pub fn snapshot(&self) -> MetricsHistorySnapshot {
        MetricsHistorySnapshot {
            nodes: self
                .nodes
                .iter()
                .map(|(k, v)| (k.clone(), v.iter().cloned().collect()))
                .collect(),
            pods: self
                .pods
                .iter()
                .map(|(k, v)| (k.clone(), v.iter().cloned().collect()))
                .collect(),
        }
    }
}

pub fn parse_cpu_millicores(raw: &str) -> u64 {
    let s = raw.trim();
    if let Some(n) = s.strip_suffix('n') {
        n.parse::<u64>().unwrap_or(0) / 1_000_000
    } else if let Some(u) = s.strip_suffix('u') {
        u.parse::<u64>().unwrap_or(0) / 1_000
    } else if let Some(m) = s.strip_suffix('m') {
        m.parse::<u64>().unwrap_or(0)
    } else {
        (s.parse::<f64>().unwrap_or(0.0) * 1000.0).round() as u64
    }
}

pub fn parse_memory_bytes(raw: &str) -> u64 {
    let s = raw.trim();
    let units: &[(&str, f64)] = &[
        ("Ki", 1024.0),
        ("Mi", 1024.0 * 1024.0),
        ("Gi", 1024.0 * 1024.0 * 1024.0),
        ("Ti", 1024.0 * 1024.0 * 1024.0 * 1024.0),
        ("K", 1000.0),
        ("M", 1000.0 * 1000.0),
        ("G", 1000.0 * 1000.0 * 1000.0),
        ("T", 1000.0 * 1000.0 * 1000.0 * 1000.0),
    ];
    for (suffix, mult) in units {
        if let Some(num) = s.strip_suffix(suffix) {
            return (num.parse::<f64>().unwrap_or(0.0) * mult).round() as u64;
        }
    }
    s.parse::<u64>().unwrap_or(0)
}

/// Shared application state for the Axum HTTP server.
#[derive(Clone)]
pub struct AppState {
    pub k8s_client: Arc<RwLock<Option<ClientState>>>,
    pub cluster_info: Arc<RwLock<Option<ClusterConnectionInfo>>>,
    pub last_k8s_error: Arc<RwLock<Option<String>>>,
    pub snapshot: Arc<RwLock<Arc<MonitorSnapshot>>>,
    pub snapshot_json: Arc<RwLock<(Arc<MonitorSnapshot>, Arc<String>)>>,
    pub updates_tx: broadcast::Sender<Arc<MonitorSnapshot>>,
    pub metrics: MetricsRegistry,
    pub rescan_tx: Arc<RwLock<Option<mpsc::Sender<()>>>>,
    pub remediation_policy: Arc<RwLock<RemediationPolicy>>,
    pub mutation_policy: Arc<RwLock<MutationPolicy>>,
    pub auto_remediation_policy: Arc<RwLock<AutoRemediationPolicy>>,
    pub mutation_audit: Arc<RwLock<VecDeque<MutationAuditEntry>>>,
    pub metrics_history: Arc<RwLock<MetricsHistoryStore>>,
    pub remediations: Arc<RwLock<Vec<RemediationRecord>>>,
    pub silences: Arc<RwLock<HashMap<String, IncidentSilence>>>,
    pub shutdown_tx: watch::Sender<bool>,
    pub shutdown_rx: watch::Receiver<bool>,
    pub default_namespace: String,
    pub api_token: Option<String>,
}

fn env_bool(name: &str) -> bool {
    std::env::var(name)
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes"))
        .unwrap_or(false)
}

fn remediation_enabled_from_env() -> bool {
    env_bool("KUBEGUARD_REMEDIATION_ENABLED")
}

fn mutation_policy_from_env(api_token: &Option<String>) -> MutationPolicy {
    let enabled = env_bool("KUBEGUARD_MUTATIONS_ENABLED");
    let allow_unauthenticated = env_bool("KUBEGUARD_ALLOW_UNAUTHENTICATED_MUTATIONS");
    let token_configured = api_token.is_some();
    let effective_enabled = enabled && (token_configured || allow_unauthenticated);
    let exec_enabled = effective_enabled
        && std::env::var("KUBEGUARD_EXEC_ENABLED")
            .map(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "false" | "0" | "no"))
            .unwrap_or(true);
    let protected_namespaces = std::env::var("KUBEGUARD_PROTECTED_NAMESPACES")
        .ok()
        .map(|raw| {
            raw.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        })
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| MutationPolicy::default().protected_namespaces);

    MutationPolicy {
        enabled,
        token_configured,
        allow_unauthenticated,
        effective_enabled,
        protected_namespaces,
        exec_enabled,
    }
}

fn auto_remediation_policy_from_env() -> AutoRemediationPolicy {
    AutoRemediationPolicy {
        enabled: env_bool("KUBEGUARD_AUTO_REMEDIATION_ENABLED"),
        ..AutoRemediationPolicy::default()
    }
}

fn api_token_from_env() -> Option<String> {
    std::env::var("KUBEGUARD_API_TOKEN")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn default_namespace_from_env() -> String {
    std::env::var("KUBEGUARD_NAMESPACE")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "kubeguard-system".to_string())
}

impl AppState {
    pub fn new(
        k8s_client: Option<kube::Client>,
        cluster_info: Option<ClusterConnectionInfo>,
        last_k8s_error: Option<String>,
    ) -> Self {
        let (updates_tx, _) = broadcast::channel(32);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let policy = RemediationPolicy {
            enabled: remediation_enabled_from_env(),
            ..RemediationPolicy::default()
        };
        let initial_snap = Arc::new(MonitorSnapshot::default());
        let initial_json =
            Arc::new(serde_json::to_string(&*initial_snap).unwrap_or_else(|_| "{}".to_string()));
        let api_token = api_token_from_env();
        let mutation_policy = mutation_policy_from_env(&api_token);
        let auto_remediation_policy = auto_remediation_policy_from_env();
        Self {
            k8s_client: Arc::new(RwLock::new(k8s_client)),
            cluster_info: Arc::new(RwLock::new(cluster_info)),
            last_k8s_error: Arc::new(RwLock::new(last_k8s_error)),
            snapshot: Arc::new(RwLock::new(initial_snap.clone())),
            snapshot_json: Arc::new(RwLock::new((initial_snap, initial_json))),
            updates_tx,
            metrics: MetricsRegistry::new(),
            rescan_tx: Arc::new(RwLock::new(None)),
            remediation_policy: Arc::new(RwLock::new(policy)),
            mutation_policy: Arc::new(RwLock::new(mutation_policy)),
            auto_remediation_policy: Arc::new(RwLock::new(auto_remediation_policy)),
            mutation_audit: Arc::new(RwLock::new(VecDeque::new())),
            metrics_history: Arc::new(RwLock::new(MetricsHistoryStore::default())),
            remediations: Arc::new(RwLock::new(Vec::new())),
            silences: Arc::new(RwLock::new(HashMap::new())),
            shutdown_tx,
            shutdown_rx,
            default_namespace: default_namespace_from_env(),
            api_token,
        }
    }

    /// Override the optional API token (primarily for testing).
    pub fn with_api_token(mut self, token: Option<String>) -> Self {
        self.api_token = token
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        self
    }
}

/// Apply offset/limit pagination to a slice and return `(paged_slice, total_len)`.
pub fn paginate_slice<T: Clone>(
    items: &[T],
    offset: Option<usize>,
    limit: Option<usize>,
    default_limit: usize,
) -> (Vec<T>, usize) {
    let total = items.len();
    let off = offset.unwrap_or(0).min(total);
    let lim = limit.unwrap_or(default_limit).clamp(1, 1000);
    let end = off.saturating_add(lim).min(total);
    (items[off..end].to_vec(), total)
}

async fn add_security_headers(mut res: Response) -> Response {
    let headers = res.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    res
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn extract_query_token(query: Option<&str>) -> Option<&str> {
    let q = query?;
    for pair in q.split('&') {
        if let Some(val) = pair.strip_prefix("token=") {
            if !val.is_empty() {
                return Some(val);
            }
        }
    }
    None
}

async fn optional_auth_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let Some(expected) = state.api_token.as_deref() else {
        return next.run(req).await;
    };

    let path = req.uri().path();
    let protected = path == "/metrics" || path == "/api" || path.starts_with("/api/");
    if !protected {
        return next.run(req).await;
    }

    let bearer = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
        .map(str::trim);

    let provided = bearer.or_else(|| extract_query_token(req.uri().query()));
    match provided {
        Some(tok) if constant_time_eq(tok.as_bytes(), expected.as_bytes()) => next.run(req).await,
        _ => (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Unauthorized: valid Bearer token required" })),
        )
            .into_response(),
    }
}

/// Build the Axum HTTP router including APIs, Prometheus metrics, SSE stream, and embedded Web UI.
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(health::healthz))
        .route("/readyz", get(health::readyz))
        .route("/metrics", get(health::prometheus_metrics))
        .route("/api/status", get(status::api_status))
        .route("/api/policies", get(status::api_policies))
        .route("/api/errors", get(errors::api_errors))
        .route("/api/errors/export", get(errors::api_errors_export))
        .route("/api/incidents", get(errors::api_incidents))
        .route("/api/incidents/:id", get(errors::api_incident_detail))
        .route(
            "/api/incidents/:id/explain",
            post(errors::api_incident_explain),
        )
        .route(
            "/api/incidents/:id/silence",
            post(errors::api_silence_incident).delete(errors::api_unsilence_incident),
        )
        .route("/api/silences", get(errors::api_list_silences))
        .route(
            "/api/silences/:fingerprint",
            delete(errors::api_delete_silence_by_fingerprint),
        )
        .route(
            "/api/notifications/test",
            post(status::api_test_notifications),
        )
        .route(
            "/api/remediations",
            get(errors::api_list_remediations).post(errors::api_create_remediation),
        )
        .route(
            "/api/remediations/:id/approve",
            post(errors::api_approve_remediation),
        )
        .route("/api/resources", get(resources::api_resources))
        .route("/api/resource/yaml", get(resources::api_resource_yaml))
        .route("/api/resources/apply", post(mutations::api_apply_yaml))
        .route(
            "/api/resources/yaml",
            axum::routing::put(mutations::api_replace_yaml),
        )
        .route("/api/resources", delete(mutations::api_delete_resource))
        .route(
            "/api/resources/quick",
            axum::routing::patch(mutations::api_quick_patch),
        )
        .route(
            "/api/resources/blast-radius",
            get(mutations::api_blast_radius),
        )
        .route("/api/audit", get(mutations::api_audit_list))
        .route("/api/metrics/history", get(resources::api_metrics_history))
        .route("/api/topology", get(resources::api_topology))
        .route("/api/hygiene", get(resources::api_hygiene))
        .route("/api/hygiene/fix", post(hygiene::api_hygiene_fix))
        .route("/api/hygiene/prune", post(hygiene::api_hygiene_prune))
        .route("/api/nodes/:name/cordon", post(nodes::api_cordon_node))
        .route("/api/nodes/:name/uncordon", post(nodes::api_uncordon_node))
        .route("/api/nodes/:name/drain", post(nodes::api_drain_node))
        .route(
            "/api/nodes/:name/metadata",
            axum::routing::patch(nodes::api_patch_node_metadata),
        )
        .route(
            "/api/workloads/:namespace/:name/revisions",
            get(workloads::api_deployment_revisions),
        )
        .route(
            "/api/workloads/:namespace/:name/rollback",
            post(workloads::api_deployment_rollback),
        )
        .route(
            "/api/policies/kill-switch",
            post(status::api_set_kill_switch),
        )
        .route(
            "/api/policies/auto-remediation",
            axum::routing::put(status::api_update_auto_remediation_policy),
        )
        .route("/api/events/stream", get(events::api_events_stream))
        .route("/api/events", get(events::api_resource_events))
        .route("/api/timeline", get(events::api_timeline))
        .route("/api/pods/:namespace/:name/logs", get(logs::api_pod_logs))
        .route(
            "/api/pods/:namespace/:name/logs/stream",
            get(logs::api_pod_logs_stream),
        )
        .route(
            "/api/pods/:namespace/:name/exec",
            get(exec::api_pod_exec_ws),
        )
        .fallback(static_handler)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            optional_auth_middleware,
        ))
        .layer(middleware::map_response(add_security_headers))
        .layer(CompressionLayer::new())
        .with_state(state)
}

async fn static_handler(uri: Uri) -> Response {
    let raw_path = uri.path().trim_start_matches('/');
    if raw_path == "api" || raw_path.starts_with("api/") {
        return (StatusCode::NOT_FOUND, "API route not found").into_response();
    }

    let path = if raw_path.is_empty() {
        "index.html"
    } else {
        raw_path
    };

    if let Some(asset) = WebAssets::get(path) {
        return serve_asset(path, asset.data.into_owned());
    }

    if let Some(index) = WebAssets::get("index.html") {
        return serve_asset("index.html", index.data.into_owned());
    }

    (StatusCode::NOT_FOUND, "Frontend assets not built").into_response()
}

fn serve_asset(path: &str, bytes: Vec<u8>) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let mut res = (StatusCode::OK, bytes).into_response();
    if let Ok(val) = HeaderValue::from_str(mime.as_ref()) {
        res.headers_mut().insert(header::CONTENT_TYPE, val);
    }
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    res
}
