use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};

use crate::{
    api::{mutations::record_audit, AppState},
    crd::SystemMonitorStatus,
    k8s::ClusterConnectionInfo,
    models::{
        ActiveMonitorInfo, AutoRemediationPolicy, KindCollectionStatus, MutationPolicy,
        RemediationPolicy,
    },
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
    mutations: MutationPolicy,
    auto_remediation: AutoRemediationPolicy,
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
    let mutations = state.mutation_policy.read().await.clone();
    let auto_remediation = state.auto_remediation_policy.read().await.clone();
    let active_monitor = state.snapshot.read().await.active_monitor.clone();
    let notifications = NotificationConfig::from_env().summary();
    Json(PoliciesApiResponse {
        remediation,
        mutations,
        auto_remediation,
        active_monitor,
        notifications,
    })
}

#[derive(Debug, Deserialize)]
pub struct KillSwitchRequest {
    pub active: bool,
}

pub async fn api_set_kill_switch(
    State(state): State<AppState>,
    Json(req): Json<KillSwitchRequest>,
) -> impl IntoResponse {
    {
        let mut policy = state.auto_remediation_policy.write().await;
        policy.kill_switch = req.active;
    }
    record_audit(
        &state,
        if req.active { "KillSwitchOn" } else { "KillSwitchOff" },
        "Policy",
        None,
        "auto-remediation",
        false,
        "ok",
        if req.active {
            "Global auto-remediation kill switch ACTIVATED".to_string()
        } else {
            "Global auto-remediation kill switch released".to_string()
        },
        None,
    )
    .await;
    let updated = state.auto_remediation_policy.read().await.clone();
    (StatusCode::OK, Json(updated))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAutoRemediationRequest {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub allowed_namespaces: Option<Vec<String>>,
    #[serde(default)]
    pub allowed_rules: Option<Vec<String>>,
    #[serde(default)]
    pub cooldown_seconds: Option<u64>,
    #[serde(default)]
    pub max_actions_per_hour: Option<usize>,
}

pub async fn api_update_auto_remediation_policy(
    State(state): State<AppState>,
    Json(req): Json<UpdateAutoRemediationRequest>,
) -> impl IntoResponse {
    let updated = {
        let mut policy = state.auto_remediation_policy.write().await;
        if let Some(v) = req.enabled {
            policy.enabled = v;
        }
        if let Some(ns) = req.allowed_namespaces {
            policy.allowed_namespaces = ns
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(rules) = req.allowed_rules {
            policy.allowed_rules = rules
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(cd) = req.cooldown_seconds {
            policy.cooldown_seconds = cd.clamp(30, 86_400);
        }
        if let Some(max) = req.max_actions_per_hour {
            policy.max_actions_per_hour = max.clamp(1, 100);
        }
        policy.clone()
    };

    record_audit(
        &state,
        "UpdateAutoRemediationPolicy",
        "Policy",
        None,
        "auto-remediation",
        false,
        "ok",
        format!(
            "Auto-remediation enabled={}, cooldown={}s, max/hr={}",
            updated.enabled, updated.cooldown_seconds, updated.max_actions_per_hour
        ),
        None,
    )
    .await;

    (StatusCode::OK, Json(updated))
}

pub async fn api_test_notifications() -> impl IntoResponse {
    let config = NotificationConfig::from_env();
    if !config.any_enabled() {
        return (
            axum::http::StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "No notification channels configured. Set KUBEGUARD_TELEGRAM_*, KUBEGUARD_DISCORD_WEBHOOK_URL, KUBEGUARD_SLACK_WEBHOOK_URL, or KUBEGUARD_WEBHOOK_URL.",
                "results": []
            })),
        );
    }
    let results = crate::notify::send_test_notification(&config).await;
    let all_ok = results.iter().all(|r| r.ok);
    (
        if all_ok {
            axum::http::StatusCode::OK
        } else {
            axum::http::StatusCode::BAD_GATEWAY
        },
        Json(serde_json::json!({
            "ok": all_ok,
            "results": results,
        })),
    )
}
