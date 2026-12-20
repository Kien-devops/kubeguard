use std::collections::BTreeMap;

use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use k8s_openapi::api::{
    core::v1::{Node, Pod},
    policy::v1::Eviction,
};
use kube::{
    api::{DeleteParams, ListParams, ObjectMeta, Patch, PatchParams, PostParams},
    Api,
};
use serde::Deserialize;
use serde_json::json;

use crate::{
    api::{
        mutations::{record_audit, trigger_rescan},
        AppState,
    },
    models::NodeTaintSummary,
    mutations::{compute_unified_diff, guard_mutation, normalize_for_diff, APPLY_FIELD_MANAGER},
};

pub async fn api_cordon_node(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> impl IntoResponse {
    set_node_unschedulable(state, name, true).await
}

pub async fn api_uncordon_node(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> impl IntoResponse {
    set_node_unschedulable(state, name, false).await
}

async fn set_node_unschedulable(
    state: AppState,
    name: String,
    unschedulable: bool,
) -> axum::response::Response {
    let policy = state.mutation_policy.read().await.clone();
    if let Err((code, msg)) = guard_mutation(&policy, "Node", None, false, false) {
        return (code, Json(json!({ "error": msg }))).into_response();
    }
    let Some(client) = state.k8s_client.read().await.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Kubernetes client is not connected" })),
        )
            .into_response();
    };

    let api: Api<Node> = Api::all(client);
    let patch = json!({ "spec": { "unschedulable": unschedulable } });
    let pp = PatchParams {
        field_manager: Some(APPLY_FIELD_MANAGER.to_string()),
        ..Default::default()
    };

    match api.patch(&name, &pp, &Patch::Merge(&patch)).await {
        Ok(_) => {
            let action = if unschedulable { "Cordon" } else { "Uncordon" };
            record_audit(
                &state,
                action,
                "Node",
                None,
                &name,
                false,
                "ok",
                format!("{action} node {name}"),
                None,
            )
            .await;
            trigger_rescan(&state).await;
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "node": name, "unschedulable": unschedulable })),
            )
                .into_response()
        }
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("Failed to update node {name}: {err}") })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DrainNodeRequest {
    #[serde(default = "default_true")]
    pub dry_run: bool,
    #[serde(default)]
    pub grace_period_seconds: Option<i64>,
}

fn default_true() -> bool {
    true
}

pub async fn api_drain_node(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(req): Json<DrainNodeRequest>,
) -> impl IntoResponse {
    let policy = state.mutation_policy.read().await.clone();
    if let Err((code, msg)) = guard_mutation(&policy, "Node", None, false, false) {
        return (code, Json(json!({ "error": msg }))).into_response();
    }
    let Some(client) = state.k8s_client.read().await.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Kubernetes client is not connected" })),
        )
            .into_response();
    };

    let nodes: Api<Node> = Api::all(client.clone());
    if !req.dry_run {
        let patch = json!({ "spec": { "unschedulable": true } });
        let pp = PatchParams {
            field_manager: Some(APPLY_FIELD_MANAGER.to_string()),
            ..Default::default()
        };
        if let Err(err) = nodes.patch(&name, &pp, &Patch::Merge(&patch)).await {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("Failed to cordon node {name}: {err}") })),
            )
                .into_response();
        }
    }

    let pods_all: Api<Pod> = Api::all(client.clone());
    let lp = ListParams::default().fields(&format!("spec.nodeName={name}"));
    let pod_list = match pods_all.list(&lp).await {
        Ok(list) => list.items,
        Err(err) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("Failed to list pods on node {name}: {err}") })),
            )
                .into_response();
        }
    };

    let mut evicted: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    for pod in pod_list {
        let pod_ns = pod.metadata.namespace.clone().unwrap_or_else(|| "default".to_string());
        let pod_name = pod.metadata.name.clone().unwrap_or_default();
        if pod_name.is_empty() {
            continue;
        }
        let is_mirror = pod
            .metadata
            .annotations
            .as_ref()
            .map(|a| a.contains_key("kubernetes.io/config.mirror"))
            .unwrap_or(false);
        let is_daemonset = pod
            .metadata
            .owner_references
            .as_ref()
            .map(|owners| owners.iter().any(|o| o.kind == "DaemonSet"))
            .unwrap_or(false);

        if is_mirror {
            skipped.push(format!("{pod_ns}/{pod_name} (mirror pod)"));
            continue;
        }
        if is_daemonset {
            skipped.push(format!("{pod_ns}/{pod_name} (DaemonSet)"));
            continue;
        }

        if req.dry_run {
            evicted.push(format!("{pod_ns}/{pod_name}"));
            continue;
        }

        let pod_api: Api<Pod> = Api::namespaced(client.clone(), &pod_ns);
        let evict_body = Eviction {
            metadata: ObjectMeta {
                name: Some(pod_name.clone()),
                namespace: Some(pod_ns.clone()),
                ..Default::default()
            },
            delete_options: Some(k8s_openapi::apimachinery::pkg::apis::meta::v1::DeleteOptions {
                grace_period_seconds: req.grace_period_seconds,
                ..Default::default()
            }),
        };
        let eviction_json = match serde_json::to_vec(&evict_body) {
            Ok(b) => b,
            Err(e) => {
                errors.push(format!("{pod_ns}/{pod_name}: {e}"));
                continue;
            }
        };
        match pod_api
            .create_subresource::<Eviction>("eviction", &pod_name, &PostParams::default(), eviction_json)
            .await
        {
            Ok(_) => evicted.push(format!("{pod_ns}/{pod_name}")),
            Err(err) => {
                // Keep strict error visibility if eviction API fails.
                errors.push(format!("{pod_ns}/{pod_name}: {err}"));
                let _ = DeleteParams::default();
            }
        }
    }

    record_audit(
        &state,
        if req.dry_run { "DrainDryRun" } else { "Drain" },
        "Node",
        None,
        &name,
        req.dry_run,
        if errors.is_empty() { "ok" } else { "partial" },
        format!(
            "Drain node {name}: {} evicted, {} skipped, {} errors",
            evicted.len(),
            skipped.len(),
            errors.len()
        ),
        None,
    )
    .await;
    if !req.dry_run {
        trigger_rescan(&state).await;
    }

    (
        StatusCode::OK,
        Json(json!({
            "node": name,
            "dryRun": req.dry_run,
            "cordoned": true,
            "evicted": evicted,
            "skipped": skipped,
            "errors": errors,
        })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeMetadataPatchRequest {
    #[serde(default)]
    pub labels: Option<BTreeMap<String, Option<String>>>,
    #[serde(default)]
    pub taints: Option<Vec<NodeTaintSummary>>,
    #[serde(default = "default_true")]
    pub dry_run: bool,
}

pub async fn api_patch_node_metadata(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(req): Json<NodeMetadataPatchRequest>,
) -> impl IntoResponse {
    let policy = state.mutation_policy.read().await.clone();
    if let Err((code, msg)) = guard_mutation(&policy, "Node", None, false, false) {
        return (code, Json(json!({ "error": msg }))).into_response();
    }
    let Some(client) = state.k8s_client.read().await.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Kubernetes client is not connected" })),
        )
            .into_response();
    };

    let api: Api<Node> = Api::all(client);
    let existing = match api.get(&name).await {
        Ok(n) => n,
        Err(err) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("Failed to fetch node {name}: {err}") })),
            )
                .into_response();
        }
    };
    let before_yaml = serde_yaml::to_string(&normalize_for_diff(
        serde_json::to_value(&existing).unwrap_or(serde_json::Value::Null),
    ))
    .unwrap_or_default();

    let mut patch = serde_json::Map::new();
    if let Some(labels) = req.labels {
        patch.insert("metadata".to_string(), json!({ "labels": labels }));
    }
    if let Some(taints) = req.taints {
        let taint_values: Vec<serde_json::Value> = taints
            .into_iter()
            .filter(|t| !t.key.trim().is_empty() && !t.effect.trim().is_empty())
            .map(|t| {
                let mut m = serde_json::Map::new();
                m.insert("key".to_string(), json!(t.key));
                if let Some(v) = t.value.filter(|s| !s.is_empty()) {
                    m.insert("value".to_string(), json!(v));
                }
                m.insert("effect".to_string(), json!(t.effect));
                serde_json::Value::Object(m)
            })
            .collect();
        patch.insert("spec".to_string(), json!({ "taints": taint_values }));
    }

    let mut pp = PatchParams {
        field_manager: Some(APPLY_FIELD_MANAGER.to_string()),
        ..Default::default()
    };
    if req.dry_run {
        pp = pp.dry_run();
    }

    match api.patch(&name, &pp, &Patch::Merge(&serde_json::Value::Object(patch))).await {
        Ok(updated) => {
            let after_yaml = serde_yaml::to_string(&normalize_for_diff(
                serde_json::to_value(&updated).unwrap_or(serde_json::Value::Null),
            ))
            .unwrap_or_default();
            let diff = compute_unified_diff(&before_yaml, &after_yaml);
            record_audit(
                &state,
                if req.dry_run { "NodeMetadataDryRun" } else { "NodeMetadata" },
                "Node",
                None,
                &name,
                req.dry_run,
                "ok",
                format!("Updated labels/taints on node {name}"),
                Some(diff.clone()),
            )
            .await;
            if !req.dry_run {
                trigger_rescan(&state).await;
            }
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "node": name, "dryRun": req.dry_run, "diff": diff })),
            )
                .into_response()
        }
        Err(err) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "error": format!("Failed to patch node metadata: {err}") })),
        )
            .into_response(),
    }
}
