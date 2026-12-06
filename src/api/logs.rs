use std::sync::atomic::Ordering;

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use k8s_openapi::api::core::v1::Pod;
use kube::{api::LogParams, Api};
use serde::{Deserialize, Serialize};

use crate::{
    api::AppState,
    collectors::logs::strip_ansi,
    error::KubeGuardError,
    k8s::{retry_k8s, DEFAULT_K8S_REQUEST_TIMEOUT, DEFAULT_K8S_RETRIES},
    validation::{is_valid_selector_value, truncate_utf8_bytes, MAX_API_LOG_BYTES},
};

#[derive(Debug, Default, Deserialize)]
pub struct PodLogsQuery {
    pub previous: Option<bool>,
    pub tail: Option<i64>,
    pub container: Option<String>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PodLogsResponse {
    namespace: String,
    pod: String,
    previous: bool,
    total_lines: usize,
    truncated: bool,
    logs: String,
}

pub async fn api_pod_logs(
    State(state): State<AppState>,
    Path((namespace, name)): Path<(String, String)>,
    Query(query): Query<PodLogsQuery>,
) -> impl IntoResponse {
    if !is_valid_selector_value(&namespace) || !is_valid_selector_value(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Invalid namespace or pod name" })),
        )
            .into_response();
    }
    let container_name = query
        .container
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(c) = container_name {
        if !is_valid_selector_value(c) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Invalid container name" })),
            )
                .into_response();
        }
    }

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
        container: container_name.map(ToString::to_string),
        previous,
        tail_lines: Some(tail_lines),
        limit_bytes: Some(MAX_API_LOG_BYTES as i64),
        ..Default::default()
    };

    state
        .metrics
        .k8s_api_requests_total
        .fetch_add(1, Ordering::Relaxed);
    match retry_k8s(
        "api_pod_logs",
        DEFAULT_K8S_REQUEST_TIMEOUT,
        DEFAULT_K8S_RETRIES,
        || pods.logs(&name, &params),
    )
    .await
    {
        Ok(raw_logs) => {
            let cleaned = strip_ansi(&raw_logs);
            let lines: Vec<&str> = cleaned.lines().collect();
            let total_lines = lines.len();
            let off = query.offset.unwrap_or(0).min(total_lines);
            let lim = query.limit.unwrap_or(total_lines.max(1)).clamp(1, 2000);
            let end = off.saturating_add(lim).min(total_lines);
            let sliced = lines[off..end].join("\n");
            let truncated = raw_logs.len() >= MAX_API_LOG_BYTES
                || sliced.len() > MAX_API_LOG_BYTES
                || end < total_lines;
            let bounded = truncate_utf8_bytes(&sliced, MAX_API_LOG_BYTES);

            (
                StatusCode::OK,
                Json(PodLogsResponse {
                    namespace,
                    pod: name,
                    previous,
                    total_lines,
                    truncated,
                    logs: bounded,
                }),
            )
                .into_response()
        }
        Err(err) => {
            state
                .metrics
                .k8s_api_errors_total
                .fetch_add(1, Ordering::Relaxed);
            let status = match &err {
                KubeGuardError::Kube(kube::Error::Api(resp)) if resp.code == 404 => {
                    StatusCode::NOT_FOUND
                }
                KubeGuardError::Kube(kube::Error::Api(resp)) if resp.code == 400 => {
                    StatusCode::BAD_REQUEST
                }
                _ => StatusCode::BAD_GATEWAY,
            };
            (
                status,
                Json(serde_json::json!({ "error": err.to_string() })),
            )
                .into_response()
        }
    }
}
