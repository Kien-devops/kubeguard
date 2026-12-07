use std::collections::BTreeMap;

use chrono::Utc;
use k8s_openapi::api::{
    apps::v1::{DaemonSet, Deployment, StatefulSet},
    core::v1::Pod,
};
use kube::{
    api::{DeleteParams, ObjectMeta, Patch, PatchParams},
    Api, Client,
};
use serde_json::json;
use tracing::{debug, warn};

use crate::{
    crd::{RemediationAction, RemediationRun, RemediationRunSpec, RemediationRunStatus},
    k8s::{retry_k8s, DEFAULT_K8S_REQUEST_TIMEOUT, DEFAULT_K8S_RETRIES},
    models::RemediationRecord,
};

const FIELD_MANAGER: &str = "kubeguard-remediator";
const MANAGED_BY_LABEL_KEY: &str = "app.kubernetes.io/managed-by";
const MANAGED_BY_LABEL_VAL: &str = "kubeguard";

fn is_pod_unhealthy_for_delete(pod: &Pod) -> bool {
    let phase = pod
        .status
        .as_ref()
        .and_then(|s| s.phase.as_deref())
        .unwrap_or("Unknown");
    if phase == "Failed" {
        return true;
    }
    let reason = pod
        .status
        .as_ref()
        .and_then(|s| s.reason.as_deref())
        .unwrap_or("");
    if reason == "Evicted" {
        return true;
    }

    let statuses = pod
        .status
        .as_ref()
        .map(|s| {
            s.init_container_statuses
                .iter()
                .flatten()
                .chain(s.container_statuses.iter().flatten())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    for cs in statuses {
        if let Some(waiting) = cs.state.as_ref().and_then(|st| st.waiting.as_ref()) {
            let r = waiting.reason.as_deref().unwrap_or("");
            if matches!(
                r,
                "CrashLoopBackOff"
                    | "ImagePullBackOff"
                    | "ErrImagePull"
                    | "CreateContainerConfigError"
            ) {
                return true;
            }
        }
        if let Some(terminated) = cs.state.as_ref().and_then(|st| st.terminated.as_ref()) {
            if terminated.exit_code != 0 {
                return true;
            }
        }
    }
    false
}

/// Execute a policy-approved, cluster-mutating remediation action against Kubernetes.
/// Requires opt-in RBAC (`deploy/rbac-remediation.yaml`).
pub async fn execute_cluster_remediation(
    client: &Client,
    record: &RemediationRecord,
) -> Result<String, String> {
    let ns = record.target_namespace.as_deref().unwrap_or("default");
    let name = &record.target_name;
    let kind = record.target_kind.as_str();

    match record.action {
        RemediationAction::RestartRollout => {
            let restarted_at = Utc::now().to_rfc3339();
            let patch = json!({
                "spec": {
                    "template": {
                        "metadata": {
                            "annotations": {
                                "kubectl.kubernetes.io/restartedAt": restarted_at
                            }
                        }
                    }
                }
            });
            let pp = PatchParams::default();
            let patch_body = Patch::Merge(&patch);
            let res = match kind {
                "Deployment" => {
                    let api: Api<Deployment> = Api::namespaced(client.clone(), ns);
                    retry_k8s(
                        "remediate_restart_deployment",
                        DEFAULT_K8S_REQUEST_TIMEOUT,
                        DEFAULT_K8S_RETRIES,
                        || api.patch(name, &pp, &patch_body),
                    )
                    .await
                    .map(|_| ())
                }
                "StatefulSet" => {
                    let api: Api<StatefulSet> = Api::namespaced(client.clone(), ns);
                    retry_k8s(
                        "remediate_restart_statefulset",
                        DEFAULT_K8S_REQUEST_TIMEOUT,
                        DEFAULT_K8S_RETRIES,
                        || api.patch(name, &pp, &patch_body),
                    )
                    .await
                    .map(|_| ())
                }
                "DaemonSet" => {
                    let api: Api<DaemonSet> = Api::namespaced(client.clone(), ns);
                    retry_k8s(
                        "remediate_restart_daemonset",
                        DEFAULT_K8S_REQUEST_TIMEOUT,
                        DEFAULT_K8S_RETRIES,
                        || api.patch(name, &pp, &patch_body),
                    )
                    .await
                    .map(|_| ())
                }
                other => {
                    return Err(format!(
                        "RestartRollout only supports Deployment, StatefulSet, or DaemonSet (got {other})"
                    ));
                }
            };
            res.map_err(format_kube_err)?;
            Ok(format!("Triggered rollout restart for {kind}/{ns}/{name}"))
        }
        RemediationAction::DeleteFailedPod => {
            if kind != "Pod" {
                return Err(format!(
                    "DeleteFailedPod requires targetKind=Pod (got {kind})"
                ));
            }
            let api: Api<Pod> = Api::namespaced(client.clone(), ns);
            let pod = retry_k8s(
                "remediate_get_pod",
                DEFAULT_K8S_REQUEST_TIMEOUT,
                DEFAULT_K8S_RETRIES,
                || api.get(name),
            )
            .await
            .map_err(format_kube_err)?;

            if !is_pod_unhealthy_for_delete(&pod) {
                return Err(format!(
                    "Refused to delete healthy pod {ns}/{name}: pod is not Failed, Evicted, or crashing"
                ));
            }

            let dp = DeleteParams::default();
            retry_k8s(
                "remediate_delete_pod",
                DEFAULT_K8S_REQUEST_TIMEOUT,
                DEFAULT_K8S_RETRIES,
                || api.delete(name, &dp),
            )
            .await
            .map_err(format_kube_err)?;

            Ok(format!("Deleted failed pod {ns}/{name}"))
        }
        RemediationAction::ScaleWorkload => {
            let replicas = record
                .replicas
                .ok_or_else(|| "replicas is required for ScaleWorkload".to_string())?;
            let patch = json!({ "spec": { "replicas": replicas } });
            let pp = PatchParams::default();
            let patch_body = Patch::Merge(&patch);
            let res = match kind {
                "Deployment" => {
                    let api: Api<Deployment> = Api::namespaced(client.clone(), ns);
                    retry_k8s(
                        "remediate_scale_deployment",
                        DEFAULT_K8S_REQUEST_TIMEOUT,
                        DEFAULT_K8S_RETRIES,
                        || api.patch(name, &pp, &patch_body),
                    )
                    .await
                    .map(|_| ())
                }
                "StatefulSet" => {
                    let api: Api<StatefulSet> = Api::namespaced(client.clone(), ns);
                    retry_k8s(
                        "remediate_scale_statefulset",
                        DEFAULT_K8S_REQUEST_TIMEOUT,
                        DEFAULT_K8S_RETRIES,
                        || api.patch(name, &pp, &patch_body),
                    )
                    .await
                    .map(|_| ())
                }
                other => {
                    return Err(format!(
                        "ScaleWorkload only supports Deployment or StatefulSet (got {other})"
                    ));
                }
            };
            res.map_err(format_kube_err)?;
            Ok(format!("Scaled {kind}/{ns}/{name} to {replicas} replicas"))
        }
        RemediationAction::RerunCollection | RemediationAction::RefreshLogs => {
            Ok(format!("Executed {:?}", record.action))
        }
    }
}

fn format_kube_err(err: crate::error::KubeGuardError) -> String {
    let msg = err.to_string();
    if msg.contains("Forbidden") || msg.contains("403") {
        format!("{msg} (hint: apply deploy/rbac-remediation.yaml to grant opt-in remediation RBAC)")
    } else {
        msg
    }
}

/// Best-effort persistence of a `RemediationRecord` into a `RemediationRun` CRD.
/// Does not fail the HTTP API if RBAC is strictly read-only.
pub async fn persist_remediation_run_cr(
    client: &Client,
    default_namespace: &str,
    record: &RemediationRecord,
    approved_by: Option<&str>,
) {
    let ns = record
        .target_namespace
        .as_deref()
        .unwrap_or(default_namespace);
    let api: Api<RemediationRun> = Api::namespaced(client.clone(), ns);

    let mut labels = BTreeMap::new();
    labels.insert(
        MANAGED_BY_LABEL_KEY.to_string(),
        MANAGED_BY_LABEL_VAL.to_string(),
    );

    let cr = RemediationRun {
        metadata: ObjectMeta {
            name: Some(record.id.clone()),
            namespace: Some(ns.to_string()),
            labels: Some(labels),
            ..Default::default()
        },
        spec: RemediationRunSpec {
            enabled: record.phase != crate::crd::RemediationPhase::Disabled,
            approval_required: true,
            action: record.action,
            target_kind: record.target_kind.clone(),
            target_namespace: record.target_namespace.clone(),
            target_name: record.target_name.clone(),
            replicas: record.replicas,
            reason: record.reason.clone(),
            incident_ref: record.incident_ref.clone(),
            requested_by: Some("ui-operator".to_string()),
            approved_by: approved_by.map(ToString::to_string),
            approval_status: record.approval_status,
        },
        status: Some(RemediationRunStatus {
            phase: record.phase,
            executed_at: record.executed_at.clone(),
            message: record.message.clone(),
            audit_log: record.audit_log.clone(),
        }),
    };

    let pp = PatchParams::apply(FIELD_MANAGER).force();
    match tokio::time::timeout(
        DEFAULT_K8S_REQUEST_TIMEOUT,
        api.patch(&record.id, &pp, &Patch::Apply(&cr)),
    )
    .await
    {
        Ok(Ok(_)) => {
            let status_patch = json!({ "status": cr.status });
            if let Err(e) = tokio::time::timeout(
                DEFAULT_K8S_REQUEST_TIMEOUT,
                api.patch_status(
                    &record.id,
                    &PatchParams::default(),
                    &Patch::Merge(&status_patch),
                ),
            )
            .await
            {
                debug!(id = %record.id, error = ?e, "Could not patch RemediationRun status");
            }
        }
        Ok(Err(e)) => {
            debug!(id = %record.id, error = %e, "Skipping RemediationRun CR sync (likely read-only RBAC)");
        }
        Err(_) => {
            warn!(id = %record.id, "Timed out syncing RemediationRun CR");
        }
    }
}
