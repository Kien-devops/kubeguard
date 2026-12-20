use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use k8s_openapi::api::apps::v1::{Deployment, ReplicaSet};
use kube::{
    api::{ListParams, Patch, PatchParams},
    Api,
};
use serde::Deserialize;
use serde_json::json;

use crate::{
    api::{
        mutations::{record_audit, trigger_rescan},
        AppState,
    },
    models::WorkloadRevisionSummary,
    mutations::{compute_unified_diff, guard_mutation, normalize_for_diff, APPLY_FIELD_MANAGER},
};

const REVISION_ANNOTATION: &str = "deployment.kubernetes.io/revision";

fn rs_revision(rs: &ReplicaSet) -> i64 {
    rs.metadata
        .annotations
        .as_ref()
        .and_then(|a| a.get(REVISION_ANNOTATION))
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0)
}

fn owned_by_deployment(rs: &ReplicaSet, dep_name: &str) -> bool {
    rs.metadata
        .owner_references
        .as_ref()
        .map(|owners| owners.iter().any(|o| o.kind == "Deployment" && o.name == dep_name))
        .unwrap_or(false)
}

pub async fn api_deployment_revisions(
    State(state): State<AppState>,
    Path((namespace, name)): Path<(String, String)>,
) -> impl IntoResponse {
    let Some(client) = state.k8s_client.read().await.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Kubernetes client is not connected" })),
        )
            .into_response();
    };

    let dep_api: Api<Deployment> = Api::namespaced(client.clone(), &namespace);
    let current_rev = dep_api
        .get(&name)
        .await
        .ok()
        .and_then(|d| d.metadata.annotations)
        .and_then(|a| a.get(REVISION_ANNOTATION).cloned())
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);

    let rs_api: Api<ReplicaSet> = Api::namespaced(client, &namespace);
    let rs_list = match rs_api.list(&ListParams::default()).await {
        Ok(list) => list.items,
        Err(err) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("Failed to list ReplicaSets: {err}") })),
            )
                .into_response();
        }
    };

    let mut revisions: Vec<WorkloadRevisionSummary> = rs_list
        .into_iter()
        .filter(|rs| owned_by_deployment(rs, &name))
        .map(|rs| {
            let revision = rs_revision(&rs);
            let images = rs
                .spec
                .as_ref()
                .and_then(|s| s.template.as_ref())
                .and_then(|t| t.spec.as_ref())
                .map(|ps| {
                    ps.containers
                        .iter()
                        .filter_map(|c| c.image.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let replicas = rs.status.as_ref().map(|s| s.replicas).unwrap_or(0);
            let ready_replicas = rs
                .status
                .as_ref()
                .and_then(|s| s.ready_replicas)
                .unwrap_or(0);
            WorkloadRevisionSummary {
                revision,
                replica_set: rs.metadata.name.unwrap_or_default(),
                created_at: rs.metadata.creation_timestamp.map(|t| t.0.to_rfc3339()),
                images,
                replicas,
                ready_replicas,
                current: revision > 0 && revision == current_rev,
            }
        })
        .collect();

    revisions.sort_by(|a, b| b.revision.cmp(&a.revision));
    (StatusCode::OK, Json(revisions)).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RollbackRequest {
    #[serde(default)]
    pub revision: Option<i64>,
    #[serde(default = "default_true")]
    pub dry_run: bool,
    #[serde(default)]
    pub force_protected: bool,
}

fn default_true() -> bool {
    true
}

pub async fn api_deployment_rollback(
    State(state): State<AppState>,
    Path((namespace, name)): Path<(String, String)>,
    Json(req): Json<RollbackRequest>,
) -> impl IntoResponse {
    let policy = state.mutation_policy.read().await.clone();
    if let Err((code, msg)) =
        guard_mutation(&policy, "Deployment", Some(&namespace), false, req.force_protected)
    {
        return (code, Json(json!({ "error": msg }))).into_response();
    }
    let Some(client) = state.k8s_client.read().await.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Kubernetes client is not connected" })),
        )
            .into_response();
    };

    let dep_api: Api<Deployment> = Api::namespaced(client.clone(), &namespace);
    let dep = match dep_api.get(&name).await {
        Ok(d) => d,
        Err(err) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("Failed to fetch Deployment {namespace}/{name}: {err}") })),
            )
                .into_response();
        }
    };
    let current_rev = dep
        .metadata
        .annotations
        .as_ref()
        .and_then(|a| a.get(REVISION_ANNOTATION))
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);

    let rs_api: Api<ReplicaSet> = Api::namespaced(client, &namespace);
    let mut owned: Vec<(i64, ReplicaSet)> = match rs_api.list(&ListParams::default()).await {
        Ok(list) => list
            .items
            .into_iter()
            .filter(|rs| owned_by_deployment(rs, &name))
            .map(|rs| (rs_revision(&rs), rs))
            .collect(),
        Err(err) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("Failed to list ReplicaSets: {err}") })),
            )
                .into_response();
        }
    };
    owned.sort_by(|a, b| b.0.cmp(&a.0));

    let target = match req.revision {
        Some(rev) => owned.into_iter().find(|(r, _)| *r == rev),
        None => owned.into_iter().find(|(r, _)| *r > 0 && *r < current_rev),
    };

    let Some((target_rev, target_rs)) = target else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "No matching target ReplicaSet revision found for rollback" })),
        )
            .into_response();
    };

    let Some(mut template) = target_rs.spec.and_then(|s| s.template) else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "error": "Target ReplicaSet has no pod template" })),
        )
            .into_response();
    };

    // Strip pod-template-hash so Deployment controller generates/matches cleanly.
    if let Some(meta) = template.metadata.as_mut() {
        if let Some(labels) = meta.labels.as_mut() {
            labels.remove("pod-template-hash");
        }
    }

    let before_yaml = serde_yaml::to_string(&normalize_for_diff(
        serde_json::to_value(&dep).unwrap_or(serde_json::Value::Null),
    ))
    .unwrap_or_default();

    let patch = json!({ "spec": { "template": template } });
    let mut pp = PatchParams {
        field_manager: Some(APPLY_FIELD_MANAGER.to_string()),
        ..Default::default()
    };
    if req.dry_run {
        pp = pp.dry_run();
    }

    match dep_api.patch(&name, &pp, &Patch::Strategic(&patch)).await {
        Ok(updated) => {
            let after_yaml = serde_yaml::to_string(&normalize_for_diff(
                serde_json::to_value(&updated).unwrap_or(serde_json::Value::Null),
            ))
            .unwrap_or_default();
            let diff = compute_unified_diff(&before_yaml, &after_yaml);
            record_audit(
                &state,
                if req.dry_run { "RollbackDryRun" } else { "Rollback" },
                "Deployment",
                Some(&namespace),
                &name,
                req.dry_run,
                "ok",
                format!("Rollback Deployment {namespace}/{name} to revision {target_rev}"),
                Some(diff.clone()),
            )
            .await;
            if !req.dry_run {
                trigger_rescan(&state).await;
            }
            (
                StatusCode::OK,
                Json(json!({
                    "ok": true,
                    "namespace": namespace,
                    "name": name,
                    "targetRevision": target_rev,
                    "dryRun": req.dry_run,
                    "diff": diff,
                })),
            )
                .into_response()
        }
        Err(err) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "error": format!("Rollback failed: {err}") })),
        )
            .into_response(),
    }
}
