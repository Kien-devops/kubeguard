use axum::{
    extract::State,
    http::{header, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Serialize;

use crate::{
    api::AppState,
    k8s::{retry_k8s, ClusterConnectionInfo, DEFAULT_K8S_REQUEST_TIMEOUT},
};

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

pub async fn healthz(State(state): State<AppState>) -> impl IntoResponse {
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

pub async fn readyz(State(state): State<AppState>) -> impl IntoResponse {
    let client_opt = state.k8s_client.read().await.clone();
    let cluster = state.cluster_info.read().await.clone();

    match client_opt {
        Some(client) => match retry_k8s(
            "readyz_apiserver_version",
            DEFAULT_K8S_REQUEST_TIMEOUT,
            0,
            || client.apiserver_version(),
        )
        .await
        {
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

pub async fn prometheus_metrics(State(state): State<AppState>) -> impl IntoResponse {
    let body = state.metrics.render_prometheus();
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
        )],
        body,
    )
}
