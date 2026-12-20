use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use k8s_openapi::api::{
    apps::v1::{DaemonSet, Deployment, StatefulSet},
    batch::v1::Job,
    core::v1::Pod,
};
use kube::{
    api::{DeleteParams, ListParams, Patch, PatchParams},
    Api,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    api::{
        mutations::{record_audit, trigger_rescan},
        AppState,
    },
    models::HygieneCategory,
    mutations::{
        compute_unified_diff, delete_resource, guard_mutation, is_protected_namespace,
        normalize_for_diff, APPLY_FIELD_MANAGER,
    },
};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HygieneFixRequest {
    pub finding_id: String,
    #[serde(default = "default_true")]
    pub dry_run: bool,
}

fn default_true() -> bool {
    true
}

pub async fn api_hygiene_fix(
    State(state): State<AppState>,
    Json(req): Json<HygieneFixRequest>,
) -> impl IntoResponse {
    let finding = state
        .snapshot
        .read()
        .await
        .hygiene
        .iter()
        .find(|f| f.id == req.finding_id)
        .cloned();

    let Some(finding) = finding else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Hygiene finding not found in current snapshot" })),
        )
            .into_response();
    };

    let policy = state.mutation_policy.read().await.clone();
    let Some(client) = state.k8s_client.read().await.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Kubernetes client is not connected" })),
        )
            .into_response();
    };

    let ns = finding.namespace.as_deref().unwrap_or("default");

    match finding.category {
        HygieneCategory::Orphaned
            if matches!(
                finding.resource_kind.as_str(),
                "Job" | "ConfigMap" | "Service" | "PersistentVolumeClaim"
            ) =>
        {
            if let Err((code, msg)) =
                guard_mutation(&policy, &finding.resource_kind, finding.namespace.as_deref(), true, false)
            {
                return (code, Json(json!({ "error": msg }))).into_response();
            }
            if req.dry_run {
                let summary = format!(
                    "Would delete orphaned {}/{}/{}",
                    finding.resource_kind, ns, finding.resource_name
                );
                return (
                    StatusCode::OK,
                    Json(json!({
                        "ok": true,
                        "dryRun": true,
                        "action": "Delete",
                        "summary": summary,
                        "diff": format!("- kind: {}\n- namespace: {}\n- name: {}", finding.resource_kind, ns, finding.resource_name),
                    })),
                )
                    .into_response();
            }

            match delete_resource(
                &client,
                &policy,
                &finding.resource_kind,
                finding.namespace.as_deref(),
                &finding.resource_name,
                None,
            )
            .await
            {
                Ok(msg) => {
                    record_audit(
                        &state,
                        "HygieneFix",
                        &finding.resource_kind,
                        finding.namespace.as_deref(),
                        &finding.resource_name,
                        false,
                        "ok",
                        msg.clone(),
                        None,
                    )
                    .await;
                    trigger_rescan(&state).await;
                    (
                        StatusCode::OK,
                        Json(json!({ "ok": true, "dryRun": false, "action": "Delete", "summary": msg, "diff": "" })),
                    )
                        .into_response()
                }
                Err((code, msg)) => (code, Json(json!({ "error": msg }))).into_response(),
            }
        }
        HygieneCategory::BestPractice
            if finding.issue.to_ascii_lowercase().contains("limits")
                && matches!(
                    finding.resource_kind.as_str(),
                    "Deployment" | "StatefulSet" | "DaemonSet"
                ) =>
        {
            if let Err((code, msg)) = guard_mutation(
                &policy,
                &finding.resource_kind,
                finding.namespace.as_deref(),
                false,
                false,
            ) {
                return (code, Json(json!({ "error": msg }))).into_response();
            }

            let fetched_json: Result<Value, String> = match finding.resource_kind.as_str() {
                "Deployment" => Api::<Deployment>::namespaced(client.clone(), ns)
                    .get(&finding.resource_name)
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
                "StatefulSet" => Api::<StatefulSet>::namespaced(client.clone(), ns)
                    .get(&finding.resource_name)
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
                _ => Api::<DaemonSet>::namespaced(client.clone(), ns)
                    .get(&finding.resource_name)
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
            };

            let original = match fetched_json {
                Ok(v) => v,
                Err(e) => return (StatusCode::BAD_GATEWAY, Json(json!({ "error": e }))).into_response(),
            };

            let containers = original
                .pointer("/spec/template/spec/containers")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();

            let mut patch_containers = Vec::new();
            for c in containers {
                let cname = c.get("name").and_then(|v| v.as_str()).unwrap_or("");
                if cname.is_empty() {
                    continue;
                }
                let has_limits = c.pointer("/resources/limits").and_then(|v| v.as_object()).map(|m| !m.is_empty()).unwrap_or(false);
                if !has_limits {
                    patch_containers.push(json!({
                        "name": cname,
                        "resources": {
                            "requests": { "cpu": "100m", "memory": "128Mi" },
                            "limits": { "cpu": "500m", "memory": "512Mi" },
                        }
                    }));
                }
            }

            if patch_containers.is_empty() {
                return (
                    StatusCode::OK,
                    Json(json!({
                        "ok": true,
                        "dryRun": req.dry_run,
                        "action": "NoOp",
                        "summary": "All containers already define resource limits",
                        "diff": "",
                    })),
                )
                    .into_response();
            }

            let patch_body = json!({
                "spec": { "template": { "spec": { "containers": patch_containers } } }
            });
            let mut pp = PatchParams {
                field_manager: Some(APPLY_FIELD_MANAGER.to_string()),
                ..Default::default()
            };
            if req.dry_run {
                pp = pp.dry_run();
            }

            let before_yaml = serde_yaml::to_string(&normalize_for_diff(original)).unwrap_or_default();
            let patched_res: Result<Value, String> = match finding.resource_kind.as_str() {
                "Deployment" => Api::<Deployment>::namespaced(client.clone(), ns)
                    .patch(&finding.resource_name, &pp, &Patch::Strategic(&patch_body))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
                "StatefulSet" => Api::<StatefulSet>::namespaced(client.clone(), ns)
                    .patch(&finding.resource_name, &pp, &Patch::Strategic(&patch_body))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
                _ => Api::<DaemonSet>::namespaced(client.clone(), ns)
                    .patch(&finding.resource_name, &pp, &Patch::Strategic(&patch_body))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|o| serde_json::to_value(o).map_err(|e| e.to_string())),
            };

            match patched_res {
                Ok(after_val) => {
                    let after_yaml =
                        serde_yaml::to_string(&normalize_for_diff(after_val)).unwrap_or_default();
                    let diff = compute_unified_diff(&before_yaml, &after_yaml);
                    let summary = format!(
                        "Applied default resource requests/limits (100m/128Mi -> 500m/512Mi) to {}/{}/{}",
                        finding.resource_kind, ns, finding.resource_name
                    );
                    record_audit(
                        &state,
                        if req.dry_run { "HygieneFixDryRun" } else { "HygieneFix" },
                        &finding.resource_kind,
                        finding.namespace.as_deref(),
                        &finding.resource_name,
                        req.dry_run,
                        "ok",
                        summary.clone(),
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
                            "dryRun": req.dry_run,
                            "action": "PatchLimits",
                            "summary": summary,
                            "diff": diff,
                        })),
                    )
                        .into_response()
                }
                Err(e) => (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "error": e }))).into_response(),
            }
        }
        _ => (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": "This hygiene finding requires manual review and has no automatic fix."
            })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HygienePruneRequest {
    pub target: String,
    #[serde(default)]
    pub namespace: Option<String>,
    #[serde(default = "default_true")]
    pub dry_run: bool,
}

pub async fn api_hygiene_prune(
    State(state): State<AppState>,
    Json(req): Json<HygienePruneRequest>,
) -> impl IntoResponse {
    let policy = state.mutation_policy.read().await.clone();
    if let Err((code, msg)) = guard_mutation(&policy, "Pod", None, false, false) {
        return (code, Json(json!({ "error": msg }))).into_response();
    }
    let Some(client) = state.k8s_client.read().await.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Kubernetes client is not connected" })),
        )
            .into_response();
    };

    let ns_filter = req.namespace.as_deref().map(str::trim).filter(|s| !s.is_empty() && *s != "all");
    let mut matched: Vec<String> = Vec::new();
    let mut deleted: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    match req.target.as_str() {
        "evicted-pods" => {
            let api: Api<Pod> = match ns_filter {
                Some(ns) => Api::namespaced(client.clone(), ns),
                None => Api::all(client.clone()),
            };
            let list = match api.list(&ListParams::default()).await {
                Ok(l) => l.items,
                Err(e) => {
                    return (StatusCode::BAD_GATEWAY, Json(json!({ "error": e.to_string() }))).into_response();
                }
            };
            for pod in list {
                let ns = pod.metadata.namespace.unwrap_or_else(|| "default".to_string());
                let name = pod.metadata.name.unwrap_or_default();
                if name.is_empty() || is_protected_namespace(&policy, &ns) {
                    continue;
                }
                let reason = pod.status.and_then(|s| s.reason).unwrap_or_default();
                if reason == "Evicted" {
                    let id = format!("{ns}/{name}");
                    matched.push(id.clone());
                    if !req.dry_run {
                        let ns_api: Api<Pod> = Api::namespaced(client.clone(), &ns);
                        match ns_api.delete(&name, &DeleteParams::default()).await {
                            Ok(_) => deleted.push(id),
                            Err(e) => errors.push(format!("{id}: {e}")),
                        }
                    }
                }
            }
        }
        "completed-jobs" => {
            let api: Api<Job> = match ns_filter {
                Some(ns) => Api::namespaced(client.clone(), ns),
                None => Api::all(client.clone()),
            };
            let list = match api.list(&ListParams::default()).await {
                Ok(l) => l.items,
                Err(e) => {
                    return (StatusCode::BAD_GATEWAY, Json(json!({ "error": e.to_string() }))).into_response();
                }
            };
            for job in list {
                let ns = job.metadata.namespace.unwrap_or_else(|| "default".to_string());
                let name = job.metadata.name.unwrap_or_default();
                if name.is_empty() || is_protected_namespace(&policy, &ns) {
                    continue;
                }
                let succeeded = job.status.and_then(|s| s.succeeded).unwrap_or(0);
                if succeeded > 0 {
                    let id = format!("{ns}/{name}");
                    matched.push(id.clone());
                    if !req.dry_run {
                        let ns_api: Api<Job> = Api::namespaced(client.clone(), &ns);
                        match ns_api.delete(&name, &DeleteParams::default()).await {
                            Ok(_) => deleted.push(id),
                            Err(e) => errors.push(format!("{id}: {e}")),
                        }
                    }
                }
            }
        }
        other => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Unsupported prune target: {other} (use evicted-pods or completed-jobs)") })),
            )
                .into_response();
        }
    }

    record_audit(
        &state,
        if req.dry_run { "HygienePruneDryRun" } else { "HygienePrune" },
        &req.target,
        ns_filter,
        "bulk",
        req.dry_run,
        if errors.is_empty() { "ok" } else { "partial" },
        format!(
            "Prune {}: {} matched, {} deleted, {} errors",
            req.target,
            matched.len(),
            deleted.len(),
            errors.len()
        ),
        None,
    )
    .await;
    if !req.dry_run && !deleted.is_empty() {
        trigger_rescan(&state).await;
    }

    (
        StatusCode::OK,
        Json(json!({
            "target": req.target,
            "dryRun": req.dry_run,
            "matched": matched,
            "deleted": deleted,
            "errors": errors,
        })),
    )
        .into_response()
}
