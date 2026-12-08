pub mod errors;
pub mod events;
pub mod health;
pub mod logs;
pub mod resources;
pub mod status;

use std::{collections::HashMap, sync::Arc};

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
    models::{IncidentSilence, MonitorSnapshot, RemediationPolicy, RemediationRecord},
};

#[derive(RustEmbed)]
#[folder = "web/dist"]
struct WebAssets;

pub type ClientState = kube::Client;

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
    pub remediations: Arc<RwLock<Vec<RemediationRecord>>>,
    pub silences: Arc<RwLock<HashMap<String, IncidentSilence>>>,
    pub shutdown_tx: watch::Sender<bool>,
    pub shutdown_rx: watch::Receiver<bool>,
    pub default_namespace: String,
    pub api_token: Option<String>,
}

fn remediation_enabled_from_env() -> bool {
    std::env::var("KUBEGUARD_REMEDIATION_ENABLED")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes"))
        .unwrap_or(false)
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
            remediations: Arc::new(RwLock::new(Vec::new())),
            silences: Arc::new(RwLock::new(HashMap::new())),
            shutdown_tx,
            shutdown_rx,
            default_namespace: default_namespace_from_env(),
            api_token: api_token_from_env(),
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
        .route("/api/topology", get(resources::api_topology))
        .route("/api/hygiene", get(resources::api_hygiene))
        .route("/api/events/stream", get(events::api_events_stream))
        .route("/api/events", get(events::api_resource_events))
        .route("/api/timeline", get(events::api_timeline))
        .route("/api/pods/:namespace/:name/logs", get(logs::api_pod_logs))
        .route(
            "/api/pods/:namespace/:name/logs/stream",
            get(logs::api_pod_logs_stream),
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
