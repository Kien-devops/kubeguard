use std::collections::HashMap;

use k8s_openapi::api::{
    apps::v1::{DaemonSet, Deployment, ReplicaSet, StatefulSet},
    batch::v1::Job,
};
use kube::ResourceExt;

use crate::{
    collectors::{
        events::{lookup_events, EventKey},
        namespace_selected,
    },
    crd::{ErrorComponent, ErrorEvent, ErrorSeverity, EvidenceRef},
    models::{compute_fingerprint, make_error_id, ErrorRecord, WorkloadSummary},
};

/// Map ReplicaSet `(namespace, name)` -> owning `(Deployment, name)` for topology/RCA.
pub fn index_replicaset_owners(replicasets: &[ReplicaSet]) -> HashMap<(String, String), String> {
    let mut map = HashMap::new();
    for rs in replicasets {
        let ns = rs.namespace().unwrap_or_else(|| "default".to_string());
        let rs_name = rs.name_any();
        if let Some(owner) = rs
            .metadata
            .owner_references
            .as_ref()
            .and_then(|refs| refs.iter().find(|r| r.kind == "Deployment"))
        {
            map.insert((ns, rs_name), owner.name.clone());
        }
    }
    map
}

pub struct WorkloadInputs<'a> {
    pub deployments: &'a [Deployment],
    pub statefulsets: &'a [StatefulSet],
    pub daemonsets: &'a [DaemonSet],
    pub jobs: &'a [Job],
}

pub fn collect_workloads(
    inputs: WorkloadInputs<'_>,
    namespaces: &[String],
    event_index: &HashMap<EventKey, Vec<ErrorEvent>>,
    now: &str,
    errors: &mut Vec<ErrorRecord>,
) -> Vec<WorkloadSummary> {
    let WorkloadInputs {
        deployments,
        statefulsets,
        daemonsets,
        jobs,
    } = inputs;
    let mut summaries = Vec::new();

    for dep in deployments {
        let ns = dep.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, namespaces) {
            continue;
        }
        let name = dep.name_any();
        let desired = dep.spec.as_ref().and_then(|s| s.replicas).unwrap_or(1);
        let ready = dep
            .status
            .as_ref()
            .and_then(|s| s.ready_replicas)
            .unwrap_or(0);
        let healthy = desired == 0 || ready >= desired;
        let issue = if !healthy {
            let symptom = format!("Deployment ready replicas {ready}/{desired}");
            errors.push(ErrorRecord {
                id: make_error_id("deploy", Some(&ns), &name, "unavailable"),
                severity: if ready == 0 {
                    ErrorSeverity::Critical
                } else {
                    ErrorSeverity::Warning
                },
                component: ErrorComponent::Workload,
                namespace: Some(ns.clone()),
                resource_kind: "Deployment".to_string(),
                resource_name: name.clone(),
                timestamp: now.to_string(),
                symptom: symptom.clone(),
                events: lookup_events(event_index, "Deployment", Some(&ns), &name),
                log_snippet: None,
                suggested_commands: vec![
                    format!("kubectl rollout status deployment/{name} -n {ns}"),
                    format!("kubectl describe deployment {name} -n {ns}"),
                ],
                fingerprint: Some(compute_fingerprint(&[
                    "Deployment",
                    &ns,
                    &name,
                    "unavailable",
                ])),
                first_seen: None,
                last_seen: None,
                occurrences: None,
                resolved_at: None,
                status: None,
                confidence: Some(90),
                impact: Some("Deployment has fewer ready replicas than desired".to_string()),
                evidence_refs: vec![EvidenceRef {
                    kind: "Replicas".to_string(),
                    summary: symptom.clone(),
                    timestamp: Some(now.to_string()),
                }],
                related_resources: Vec::new(),
                recommended_actions: vec![format!(
                    "Check ReplicaSet and Pod status for deployment/{name}"
                )],
                runbook_url: None,
            });
            Some(symptom)
        } else {
            None
        };
        summaries.push(WorkloadSummary {
            kind: "Deployment".to_string(),
            namespace: ns,
            name,
            desired,
            ready,
            healthy,
            issue,
        });
    }

    for sts in statefulsets {
        let ns = sts.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, namespaces) {
            continue;
        }
        let name = sts.name_any();
        let desired = sts.spec.as_ref().and_then(|s| s.replicas).unwrap_or(1);
        let ready = sts
            .status
            .as_ref()
            .and_then(|s| s.ready_replicas)
            .unwrap_or(0);
        let healthy = desired == 0 || ready >= desired;
        let issue = if !healthy {
            let symptom = format!("StatefulSet ready replicas {ready}/{desired}");
            errors.push(ErrorRecord {
                id: make_error_id("sts", Some(&ns), &name, "unavailable"),
                severity: if ready == 0 {
                    ErrorSeverity::Critical
                } else {
                    ErrorSeverity::Warning
                },
                component: ErrorComponent::Workload,
                namespace: Some(ns.clone()),
                resource_kind: "StatefulSet".to_string(),
                resource_name: name.clone(),
                timestamp: now.to_string(),
                symptom: symptom.clone(),
                events: lookup_events(event_index, "StatefulSet", Some(&ns), &name),
                log_snippet: None,
                suggested_commands: vec![format!("kubectl describe statefulset {name} -n {ns}")],
                fingerprint: Some(compute_fingerprint(&[
                    "StatefulSet",
                    &ns,
                    &name,
                    "unavailable",
                ])),
                first_seen: None,
                last_seen: None,
                occurrences: None,
                resolved_at: None,
                status: None,
                confidence: Some(90),
                impact: Some("StatefulSet has fewer ready replicas than desired".to_string()),
                evidence_refs: vec![EvidenceRef {
                    kind: "Replicas".to_string(),
                    summary: symptom.clone(),
                    timestamp: Some(now.to_string()),
                }],
                related_resources: Vec::new(),
                recommended_actions: vec![format!(
                    "Check pods and PVCs bound to statefulset/{name}"
                )],
                runbook_url: None,
            });
            Some(symptom)
        } else {
            None
        };
        summaries.push(WorkloadSummary {
            kind: "StatefulSet".to_string(),
            namespace: ns,
            name,
            desired,
            ready,
            healthy,
            issue,
        });
    }

    for ds in daemonsets {
        let ns = ds.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, namespaces) {
            continue;
        }
        let name = ds.name_any();
        let desired = ds
            .status
            .as_ref()
            .map(|s| s.desired_number_scheduled)
            .unwrap_or(0);
        let ready = ds.status.as_ref().map(|s| s.number_ready).unwrap_or(0);
        let unavailable = ds
            .status
            .as_ref()
            .and_then(|s| s.number_unavailable)
            .unwrap_or(0);
        let healthy = desired == 0 || (unavailable == 0 && ready >= desired);
        let issue = if !healthy {
            let symptom = format!("DaemonSet unavailable={unavailable} (ready {ready}/{desired})");
            errors.push(ErrorRecord {
                id: make_error_id("ds", Some(&ns), &name, "unavailable"),
                severity: ErrorSeverity::Warning,
                component: ErrorComponent::Workload,
                namespace: Some(ns.clone()),
                resource_kind: "DaemonSet".to_string(),
                resource_name: name.clone(),
                timestamp: now.to_string(),
                symptom: symptom.clone(),
                events: lookup_events(event_index, "DaemonSet", Some(&ns), &name),
                log_snippet: None,
                suggested_commands: vec![format!("kubectl describe daemonset {name} -n {ns}")],
                fingerprint: Some(compute_fingerprint(&[
                    "DaemonSet",
                    &ns,
                    &name,
                    "unavailable",
                ])),
                first_seen: None,
                last_seen: None,
                occurrences: None,
                resolved_at: None,
                status: None,
                confidence: Some(88),
                impact: Some("DaemonSet pods are not ready on all scheduled nodes".to_string()),
                evidence_refs: vec![EvidenceRef {
                    kind: "Replicas".to_string(),
                    summary: symptom.clone(),
                    timestamp: Some(now.to_string()),
                }],
                related_resources: Vec::new(),
                recommended_actions: vec![format!(
                    "Check DaemonSet pods on unready nodes for {ns}/{name}"
                )],
                runbook_url: None,
            });
            Some(symptom)
        } else {
            None
        };
        summaries.push(WorkloadSummary {
            kind: "DaemonSet".to_string(),
            namespace: ns,
            name,
            desired,
            ready,
            healthy,
            issue,
        });
    }

    for job in jobs {
        let ns = job.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, namespaces) {
            continue;
        }
        let name = job.name_any();
        let desired = job.spec.as_ref().and_then(|s| s.completions).unwrap_or(1);
        let failed = job.status.as_ref().and_then(|s| s.failed).unwrap_or(0);
        let succeeded = job.status.as_ref().and_then(|s| s.succeeded).unwrap_or(0);
        let active = job.status.as_ref().and_then(|s| s.active).unwrap_or(0);
        let has_failed_condition = job
            .status
            .as_ref()
            .and_then(|s| s.conditions.as_ref())
            .map(|conds| {
                conds
                    .iter()
                    .any(|c| c.type_ == "Failed" && c.status == "True")
            })
            .unwrap_or(false);
        let healthy = !has_failed_condition && !(failed > 0 && succeeded < desired && active == 0);
        let issue = if !healthy {
            let symptom = format!("Job failed with {failed} failed attempt(s)");
            errors.push(ErrorRecord {
                id: make_error_id("job", Some(&ns), &name, "failed"),
                severity: if has_failed_condition {
                    ErrorSeverity::Critical
                } else {
                    ErrorSeverity::Warning
                },
                component: ErrorComponent::Workload,
                namespace: Some(ns.clone()),
                resource_kind: "Job".to_string(),
                resource_name: name.clone(),
                timestamp: now.to_string(),
                symptom: symptom.clone(),
                events: lookup_events(event_index, "Job", Some(&ns), &name),
                log_snippet: None,
                suggested_commands: vec![format!("kubectl describe job {name} -n {ns}")],
                fingerprint: Some(compute_fingerprint(&["Job", &ns, &name, "failed"])),
                first_seen: None,
                last_seen: None,
                occurrences: None,
                resolved_at: None,
                status: None,
                confidence: Some(92),
                impact: Some("Batch job failed to reach desired completions".to_string()),
                evidence_refs: vec![EvidenceRef {
                    kind: "JobStatus".to_string(),
                    summary: symptom.clone(),
                    timestamp: Some(now.to_string()),
                }],
                related_resources: Vec::new(),
                recommended_actions: vec![format!("Inspect failed pods owned by job/{name}")],
                runbook_url: None,
            });
            Some(symptom)
        } else {
            None
        };
        summaries.push(WorkloadSummary {
            kind: "Job".to_string(),
            namespace: ns,
            name,
            desired,
            ready: succeeded,
            healthy,
            issue,
        });
    }

    summaries
}
