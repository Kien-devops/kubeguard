use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use chrono::Utc;
use serde::Deserialize;

use crate::{
    api::AppState,
    models::MutationAuditEntry,
    mutations::{
        apply_yaml_documents, compute_blast_radius, delete_resource, quick_patch_resource,
        replace_resource_yaml, QuickPatchOp,
    },
};

const MAX_AUDIT_ENTRIES: usize = 200;

pub async fn record_audit(
    state: &AppState,
    action: &str,
    kind: &str,
    namespace: Option<&str>,
    name: &str,
    dry_run: bool,
    status: &str,
    summary: String,
    diff_preview: Option<String>,
) {
    let now = Utc::now().to_rfc3339();
    let id = format!(
        "aud-{}",
        Utc::now().timestamp_nanos_opt().unwrap_or(0)
    );
    let entry = MutationAuditEntry {
        id,
        timestamp: now,
        action: action.to_string(),
        kind: kind.to_string(),
        namespace: namespace.map(str::to_string),
        name: name.to_string(),
        dry_run,
        status: status.to_string(),
        summary,
        diff_preview: diff_preview.filter(|d| !d.is_empty()),
    };
    let mut guard = state.mutation_audit.write().await;
    guard.push_front(entry);
    while guard.len() > MAX_AUDIT_ENTRIES {
        guard.pop_back();
    }
}

pub async fn trigger_rescan(state: &AppState) {
    if let Some(tx) = state.rescan_tx.read().await.as_ref() {
        let _ = tx.try_send(());
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyYamlRequest {
    pub yaml: String,
    #[serde(default)]
    pub namespace: Option<String>,
    #[serde(default = "default_true")]
    pub dry_run: bool,
    #[serde(default)]
    pub force_protected: bool,
}

fn default_true() -> bool {
    true
}

pub async fn api_apply_yaml(
    State(state): State<AppState>,
    Json(req): Json<ApplyYamlRequest>,
) -> impl IntoResponse {
    let policy = state.mutation_policy.read().await.clone();
    let Some(client) = state.k8s_client.read().await.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": "Kubernetes client is not connected" })),
        )
            .into_response();
    };

    match apply_yaml_documents(
        &client,
        &policy,
        &req.yaml,
        req.namespace.as_deref(),
        req.dry_run,
        req.force_protected,
    )
    .await
    {
        Ok(results) => {
            for r in &results {
                record_audit(
                    &state,
                    if req.dry_run { "ApplyDryRun" } else { "Apply" },
                    &r.kind,
                    r.namespace.as_deref(),
                    &r.name,
                    req.dry_run,
                    "ok",
                    format!("{} {}/{}", r.action, r.kind, r.name),
                    Some(r.diff.clone()),
                )
                .await;
            }
            if !req.dry_run {
                trigger_rescan(&state).await;
            }
            (
                StatusCode::OK,
                Json(serde_json::json!({ "results": results })),
            )
                .into_response()
        }
        Err((code, msg)) => (code, Json(serde_json::json!({ "error": msg }))).into_response(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceYamlRequest {
    pub kind: String,
    #[serde(default)]
    pub namespace: Option<String>,
    pub name: String,
    pub yaml: String,
    #[serde(default)]
    pub resource_version: Option<String>,
    #[serde(default = "default_true")]
    pub dry_run: bool,
    #[serde(default)]
    pub force_protected: bool,
}

pub async fn api_replace_yaml(
    State(state): State<AppState>,
    Json(req): Json<ReplaceYamlRequest>,
) -> impl IntoResponse {
    let policy = state.mutation_policy.read().await.clone();
    let Some(client) = state.k8s_client.read().await.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": "Kubernetes client is not connected" })),
        )
            .into_response();
    };

    match replace_resource_yaml(
        &client,
        &policy,
        &req.kind,
        req.namespace.as_deref(),
        &req.name,
        &req.yaml,
        req.resource_version.as_deref(),
        req.dry_run,
        req.force_protected,
    )
    .await
    {
        Ok(result) => {
            record_audit(
                &state,
                if req.dry_run { "EditYamlDryRun" } else { "EditYaml" },
                &result.kind,
                result.namespace.as_deref(),
                &result.name,
                req.dry_run,
                "ok",
                format!("{} {}/{}", result.action, result.kind, result.name),
                Some(result.diff.clone()),
            )
            .await;
            if !req.dry_run {
                trigger_rescan(&state).await;
            }
            (StatusCode::OK, Json(result)).into_response()
        }
        Err((code, msg)) => (code, Json(serde_json::json!({ "error": msg }))).into_response(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteResourceRequest {
    pub kind: String,
    #[serde(default)]
    pub namespace: Option<String>,
    pub name: String,
    pub confirm_name: String,
    #[serde(default)]
    pub grace_period_seconds: Option<u32>,
}

pub async fn api_delete_resource(
    State(state): State<AppState>,
    Json(req): Json<DeleteResourceRequest>,
) -> impl IntoResponse {
    if req.confirm_name.trim() != req.name.trim() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": format!("Confirmation name mismatch: type '{}' to confirm deletion", req.name)
            })),
        )
            .into_response();
    }

    let policy = state.mutation_policy.read().await.clone();
    let Some(client) = state.k8s_client.read().await.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": "Kubernetes client is not connected" })),
        )
            .into_response();
    };

    match delete_resource(
        &client,
        &policy,
        &req.kind,
        req.namespace.as_deref(),
        &req.name,
        req.grace_period_seconds,
    )
    .await
    {
        Ok(msg) => {
            record_audit(
                &state,
                "Delete",
                &req.kind,
                req.namespace.as_deref(),
                &req.name,
                false,
                "ok",
                msg.clone(),
                None,
            )
            .await;
            trigger_rescan(&state).await;
            (
                StatusCode::OK,
                Json(serde_json::json!({ "ok": true, "message": msg })),
            )
                .into_response()
        }
        Err((code, msg)) => (code, Json(serde_json::json!({ "error": msg }))).into_response(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickPatchRequest {
    pub kind: String,
    #[serde(default)]
    pub namespace: Option<String>,
    pub name: String,
    pub patch: QuickPatchOp,
    #[serde(default = "default_true")]
    pub dry_run: bool,
    #[serde(default)]
    pub force_protected: bool,
}

pub async fn api_quick_patch(
    State(state): State<AppState>,
    Json(req): Json<QuickPatchRequest>,
) -> impl IntoResponse {
    let policy = state.mutation_policy.read().await.clone();
    let Some(client) = state.k8s_client.read().await.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": "Kubernetes client is not connected" })),
        )
            .into_response();
    };

    match quick_patch_resource(
        &client,
        &policy,
        &req.kind,
        req.namespace.as_deref(),
        &req.name,
        req.patch,
        req.dry_run,
        req.force_protected,
    )
    .await
    {
        Ok(result) => {
            record_audit(
                &state,
                if req.dry_run { "QuickPatchDryRun" } else { "QuickPatch" },
                &result.kind,
                result.namespace.as_deref(),
                &result.name,
                req.dry_run,
                "ok",
                format!("Quick patched {}/{}", result.kind, result.name),
                Some(result.diff.clone()),
            )
            .await;
            if !req.dry_run {
                trigger_rescan(&state).await;
            }
            (StatusCode::OK, Json(result)).into_response()
        }
        Err((code, msg)) => (code, Json(serde_json::json!({ "error": msg }))).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct BlastRadiusQuery {
    pub kind: String,
    pub namespace: Option<String>,
    pub name: String,
}

pub async fn api_blast_radius(
    State(state): State<AppState>,
    Query(query): Query<BlastRadiusQuery>,
) -> impl IntoResponse {
    let snap = state.snapshot.read().await;
    let report = compute_blast_radius(
        &snap.topology,
        query.kind.trim(),
        query.namespace.as_deref(),
        query.name.trim(),
    );
    (StatusCode::OK, Json(report))
}

pub async fn api_audit_list(State(state): State<AppState>) -> impl IntoResponse {
    let entries: Vec<MutationAuditEntry> = state.mutation_audit.read().await.iter().cloned().collect();
    (StatusCode::OK, Json(entries))
}
