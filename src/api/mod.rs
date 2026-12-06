pub mod errors;
pub mod events;
pub mod health;
pub mod logs;
pub mod resources;
pub mod status;

use std::sync::Arc;

use axum::{
    http::{header, HeaderValue, StatusCode, Uri},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
    Router,
};
use rust_embed::RustEmbed;
use tokio::sync::{broadcast, mpsc, watch, RwLock};

use crate::{
    k8s::ClusterConnectionInfo,
    metrics::MetricsRegistry,
    models::{MonitorSnapshot, RemediationPolicy, RemediationRecord},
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
    pub updates_tx: broadcast::Sender<Arc<MonitorSnapshot>>,
    pub metrics: MetricsRegistry,
    pub rescan_tx: Arc<RwLock<Option<mpsc::Sender<()>>>>,
    pub remediation_policy: Arc<RwLock<RemediationPolicy>>,
    pub remediations: Arc<RwLock<Vec<RemediationRecord>>>,
    pub shutdown_tx: watch::Sender<bool>,
    pub shutdown_rx: watch::Receiver<bool>,
}

fn remediation_enabled_from_env() -> bool {
    std::env::var("KUBEGUARD_REMEDIATION_ENABLED")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes"))
        .unwrap_or(false)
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
        Self {
            k8s_client: Arc::new(RwLock::new(k8s_client)),
            cluster_info: Arc::new(RwLock::new(cluster_info)),
            last_k8s_error: Arc::new(RwLock::new(last_k8s_error)),
            snapshot: Arc::new(RwLock::new(Arc::new(MonitorSnapshot::default()))),
            updates_tx,
            metrics: MetricsRegistry::new(),
            rescan_tx: Arc::new(RwLock::new(None)),
            remediation_policy: Arc::new(RwLock::new(policy)),
            remediations: Arc::new(RwLock::new(Vec::new())),
            shutdown_tx,
            shutdown_rx,
        }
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
            "/api/remediations",
            get(errors::api_list_remediations).post(errors::api_create_remediation),
        )
        .route(
            "/api/remediations/:id/approve",
            post(errors::api_approve_remediation),
        )
        .route("/api/resources", get(resources::api_resources))
        .route("/api/topology", get(resources::api_topology))
        .route("/api/events/stream", get(events::api_events_stream))
        .route("/api/events", get(events::api_resource_events))
        .route("/api/timeline", get(events::api_timeline))
        .route("/api/pods/:namespace/:name/logs", get(logs::api_pod_logs))
        .fallback(static_handler)
        .layer(middleware::map_response(add_security_headers))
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
