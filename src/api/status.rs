use axum::{extract::State, response::IntoResponse, Json};
use serde::Serialize;

use crate::{
    api::AppState,
    crd::SystemMonitorStatus,
    k8s::ClusterConnectionInfo,
    models::{ActiveMonitorInfo, KindCollectionStatus, RemediationPolicy},
    notify::{NotificationChannelSummary, NotificationConfig},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusApiResponse {
    k8s_connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    cluster: Option<ClusterConnectionInfo>,
    monitor: SystemMonitorStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    active_monitor: Option<ActiveMonitorInfo>,
    collection_health: Vec<KindCollectionStatus>,
    stale: bool,
    metrics_available: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PoliciesApiResponse {
    remediation: RemediationPolicy,
    #[serde(skip_serializing_if = "Option::is_none")]
    active_monitor: Option<ActiveMonitorInfo>,
    notifications: NotificationChannelSummary,
}

pub async fn api_status(State(state): State<AppState>) -> impl IntoResponse {
    let connected = state.k8s_client.read().await.is_some();
    let cluster = state.cluster_info.read().await.clone();
    let snap = state.snapshot.read().await.clone();

    Json(StatusApiResponse {
        k8s_connected: connected,
        cluster,
        monitor: snap.status.clone(),
        active_monitor: snap.active_monitor.clone(),
        collection_health: snap.collection_health.clone(),
        stale: snap.stale,
        metrics_available: snap.metrics_available,
    })
}

pub async fn api_policies(State(state): State<AppState>) -> impl IntoResponse {
    let remediation = state.remediation_policy.read().await.clone();
    let active_monitor = state.snapshot.read().await.active_monitor.clone();
    let notifications = NotificationConfig::from_env().summary();
    Json(PoliciesApiResponse {
        remediation,
        active_monitor,
        notifications,
    })
}
