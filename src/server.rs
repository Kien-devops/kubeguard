use std::{convert::Infallible, sync::Arc, time::Duration};

use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderValue, StatusCode, Uri},
    response::{
        sse::{Event as SseEvent, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::get,
    Json, Router,
};
use futures::stream::{self, Stream};
use k8s_openapi::api::core::v1::{Event as K8sEvent, Pod};
use kube::{
    api::{ListParams, LogParams},
    Api,
};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, RwLock};

use crate::{
    crd::{ErrorEvent, SystemMonitorStatus},
    export::render_markdown_report,
    k8s::ClusterConnectionInfo,
    models::{ErrorRecord, MonitorSnapshot},
};

#[derive(RustEmbed)]
#[folder = "web/dist"]
struct WebAssets;

/// Shared application state for the Axum HTTP server.
#[derive(Clone)]
pub struct AppState {
    pub k8s_client: Arc<RwLock<Option<ClientState>>>,
    pub cluster_info: Arc<RwLock<Option<ClusterConnectionInfo>>>,
    pub last_k8s_error: Arc<RwLock<Option<String>>>,
    pub snapshot: Arc<RwLock<Arc<MonitorSnapshot>>>,
    pub updates_tx: broadcast::Sender<Arc<MonitorSnapshot>>,
}

pub type ClientState = kube::Client;

impl AppState {
    pub fn new(
        k8s_client: Option<kube::Client>,
        cluster_info: Option<ClusterConnectionInfo>,
        last_k8s_error: Option<String>,
    ) -> Self {
        let (updates_tx, _) = broadcast::channel(32);
        Self {
            k8s_client: Arc::new(RwLock::new(k8s_client)),
            cluster_info: Arc::new(RwLock::new(cluster_info)),
            last_k8s_error: Arc::new(RwLock::new(last_k8s_error)),
            snapshot: Arc::new(RwLock::new(Arc::new(MonitorSnapshot::default()))),
            updates_tx,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthResponse {
    status: &'static str,
    version: &'static str,
    k8s_connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    cluster: Option<ClusterConnectionInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusApiResponse {
    k8s_connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    cluster: Option<ClusterConnectionInfo>,
    monitor: SystemMonitorStatus,
}

#[derive(Debug, Default, Deserialize)]
pub struct ErrorFilterQuery {
    pub namespace: Option<String>,
    pub severity: Option<String>,
    pub component: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ExportQuery {
    pub format: Option<String>,
    pub namespace: Option<String>,
    pub severity: Option<String>,
    pub component: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct PodLogsQuery {
    pub previous: Option<bool>,
    pub tail: Option<i64>,
    pub container: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct EventsQuery {
    pub kind: Option<String>,
    pub namespace: Option<String>,
    pub name: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PodLogsResponse {
    namespace: String,
    pod: String,
    previous: bool,
    logs: String,
}

/// Build the Axum HTTP router including APIs, SSE stream, and embedded Web UI.
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/api/status", get(api_status))
        .route("/api/errors", get(api_errors))
        .route("/api/errors/export", get(api_errors_export))
        .route("/api/resources", get(api_resources))
        .route("/api/events/stream", get(api_events_stream))
        .route("/api/events", get(api_resource_events))
        .route("/api/pods/:namespace/:name/logs", get(api_pod_logs))
        .fallback(static_handler)
        .with_state(state)
}

async fn healthz(State(state): State<AppState>) -> impl IntoResponse {
    let connected = state.k8s_client.read().await.is_some();
    let cluster = state.cluster_info.read().await.clone();
    let error = state.last_k8s_error.read().await.clone();

    (
        StatusCode::OK,
        Json(HealthResponse {
            status: "ok",
            version: env!("CARGO_PKG_VERSION"),
            k8s_connected: connected,
            cluster,
            error,
        }),
    )
}

async fn readyz(State(state): State<AppState>) -> impl IntoResponse {
    let client_opt = state.k8s_client.read().await.clone();
    let cluster = state.cluster_info.read().await.clone();

    match client_opt {
        Some(client) => match client.apiserver_version().await {
            Ok(_) => (
                StatusCode::OK,
                Json(HealthResponse {
                    status: "ready",
                    version: env!("CARGO_PKG_VERSION"),
                    k8s_connected: true,
                    cluster,
                    error: None,
                }),
            ),
            Err(err) => (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(HealthResponse {
                    status: "not_ready",
                    version: env!("CARGO_PKG_VERSION"),
                    k8s_connected: false,
                    cluster: None,
                    error: Some(err.to_string()),
                }),
            ),
        },
        None => {
            let error = state.last_k8s_error.read().await.clone();
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(HealthResponse {
                    status: "not_ready",
                    version: env!("CARGO_PKG_VERSION"),
                    k8s_connected: false,
                    cluster: None,
                    error,
                }),
            )
        }
    }
}

async fn api_status(State(state): State<AppState>) -> impl IntoResponse {
    let connected = state.k8s_client.read().await.is_some();
    let cluster = state.cluster_info.read().await.clone();
    let monitor = state.snapshot.read().await.status.clone();

    Json(StatusApiResponse {
        k8s_connected: connected,
        cluster,
        monitor,
    })
}

fn filter_errors(
    errors: &[ErrorRecord],
    namespace: Option<&str>,
    severity: Option<&str>,
    component: Option<&str>,
) -> Vec<ErrorRecord> {
    errors
        .iter()
        .filter(|err| {
            if let Some(ns) = namespace.filter(|s| !s.is_empty() && *s != "all") {
                let err_ns = err.namespace.as_deref().unwrap_or("cluster");
                if !err_ns.eq_ignore_ascii_case(ns) {
                    return false;
                }
            }
            if let Some(sev) = severity.filter(|s| !s.is_empty() && *s != "all") {
                let err_sev = format!("{:?}", err.severity);
                if !err_sev.eq_ignore_ascii_case(sev) {
                    return false;
                }
            }
            if let Some(comp) = component.filter(|s| !s.is_empty() && *s != "all") {
                let err_comp = format!("{:?}", err.component);
                if !err_comp.eq_ignore_ascii_case(comp) {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect()
}

async fn api_errors(
    State(state): State<AppState>,
    Query(query): Query<ErrorFilterQuery>,
) -> impl IntoResponse {
    let snap = state.snapshot.read().await;
    let filtered = filter_errors(
        &snap.errors,
        query.namespace.as_deref(),
        query.severity.as_deref(),
        query.component.as_deref(),
    );
    Json(filtered)
}

async fn api_errors_export(
    State(state): State<AppState>,
    Query(query): Query<ExportQuery>,
) -> impl IntoResponse {
    let snap = state.snapshot.read().await;
    let filtered = filter_errors(
        &snap.errors,
        query.namespace.as_deref(),
        query.severity.as_deref(),
        query.component.as_deref(),
    );

    let format = query.format.as_deref().unwrap_or("md").to_ascii_lowercase();
    if format == "json" {
        let body = serde_json::to_string_pretty(&filtered).unwrap_or_else(|_| "[]".to_string());
        (
            StatusCode::OK,
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/json; charset=utf-8"),
                ),
                (
                    header::CONTENT_DISPOSITION,
                    HeaderValue::from_static("attachment; filename=\"kubeguard-errors.json\""),
                ),
            ],
            body,
        )
            .into_response()
    } else {
        let body = render_markdown_report(&filtered);
        (
            StatusCode::OK,
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/markdown; charset=utf-8"),
                ),
                (
                    header::CONTENT_DISPOSITION,
                    HeaderValue::from_static("attachment; filename=\"kubeguard-errors.md\""),
                ),
            ],
            body,
        )
            .into_response()
    }
}

async fn api_resources(State(state): State<AppState>) -> impl IntoResponse {
    let snap = state.snapshot.read().await.clone();
    match serde_json::to_vec(&*snap) {
        Ok(bytes) => (
            StatusCode::OK,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )],
            bytes,
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn api_events_stream(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let rx = state.updates_tx.subscribe();
    let snapshot_arc = state.snapshot.clone();

    let stream = stream::unfold((true, snapshot_arc, rx), |(first, snap_arc, mut rx)| async move {
        if first {
            let current = snap_arc.read().await.clone();
            let data = serde_json::to_string(&*current).unwrap_or_else(|_| "{}".to_string());
            let event = SseEvent::default().event("snapshot").data(data);
            return Some((Ok(event), (false, snap_arc, rx)));
        }

        loop {
            match rx.recv().await {
                Ok(next_snap) => {
                    let data =
                        serde_json::to_string(&*next_snap).unwrap_or_else(|_| "{}".to_string());
                    let event = SseEvent::default().event("snapshot").data(data);
                    return Some((Ok(event), (false, snap_arc, rx)));
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let current = snap_arc.read().await.clone();
                    let data = serde_json::to_string(&*current).unwrap_or_else(|_| "{}".to_string());
                    let event = SseEvent::default().event("snapshot").data(data);
                    return Some((Ok(event), (false, snap_arc, rx)));
                }
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    });

    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

fn is_valid_selector_value(val: &str) -> bool {
    !val.is_empty()
        && val.len() <= 253
        && val
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

async fn api_resource_events(
    State(state): State<AppState>,
    Query(query): Query<EventsQuery>,
) -> impl IntoResponse {
    let mut selectors = Vec::new();
    if let Some(kind) = query.kind.as_deref().filter(|s| !s.is_empty()) {
        if !is_valid_selector_value(kind) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Invalid 'kind' query parameter" })),
            )
                .into_response();
        }
        selectors.push(format!("involvedObject.kind={kind}"));
    }
    if let Some(name) = query.name.as_deref().filter(|s| !s.is_empty()) {
        if !is_valid_selector_value(name) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Invalid 'name' query parameter" })),
            )
                .into_response();
        }
        selectors.push(format!("involvedObject.name={name}"));
    }

    let client = match state.k8s_client.read().await.clone() {
        Some(c) => c,
        None => return (StatusCode::SERVICE_UNAVAILABLE, Json(Vec::<ErrorEvent>::new())).into_response(),
    };

    let api: Api<K8sEvent> = match query.namespace.as_deref() {
        Some(ns) if !ns.is_empty() && ns != "cluster" => Api::namespaced(client, ns),
        _ => Api::all(client),
    };

    let lp = if selectors.is_empty() {
        ListParams::default()
    } else {
        ListParams::default().fields(&selectors.join(","))
    };

    match api.list(&lp).await {
        Ok(list) => {
            let mut events: Vec<ErrorEvent> = list
                .items
                .into_iter()
                .map(|ev| ErrorEvent {
                    event_type: ev.type_,
                    reason: ev.reason.unwrap_or_else(|| "Unknown".to_string()),
                    message: ev.message.unwrap_or_default(),
                    count: ev.count,
                    last_seen: ev
                        .last_timestamp
                        .map(|t| t.0.to_rfc3339())
                        .or_else(|| ev.event_time.map(|t| t.0.to_rfc3339())),
                })
                .collect();
            events.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
            events.truncate(20);
            (StatusCode::OK, Json(events)).into_response()
        }
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn api_pod_logs(
    State(state): State<AppState>,
    Path((namespace, name)): Path<(String, String)>,
    Query(query): Query<PodLogsQuery>,
) -> impl IntoResponse {
    let client = match state.k8s_client.read().await.clone() {
        Some(c) => c,
        None => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({ "error": "Kubernetes client not connected" })),
            )
                .into_response()
        }
    };

    let previous = query.previous.unwrap_or(false);
    let tail_lines = query.tail.unwrap_or(100).clamp(1, 2000);
    let pods: Api<Pod> = Api::namespaced(client, &namespace);
    let params = LogParams {
        container: query.container,
        previous,
        tail_lines: Some(tail_lines),
        ..Default::default()
    };

    match pods.logs(&name, &params).await {
        Ok(logs) => (
            StatusCode::OK,
            Json(PodLogsResponse {
                namespace,
                pod: name,
                previous,
                logs,
            }),
        )
            .into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn static_handler(uri: Uri) -> Response {
    let raw_path = uri.path().trim_start_matches('/');
    if raw_path.starts_with("api/") {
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

    // SPA fallback
    if let Some(index) = WebAssets::get("index.html") {
        return serve_asset("index.html", index.data.into_owned());
    }

    (StatusCode::NOT_FOUND, "Frontend assets not embedded").into_response()
}

fn serve_asset(path: &str, bytes: Vec<u8>) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime.as_ref())
        .body(axum::body::Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}
