use std::collections::HashMap;

use k8s_openapi::api::core::v1::PersistentVolumeClaim;
use kube::ResourceExt;

use crate::{
    collectors::{
        events::{lookup_events, EventKey},
        namespace_selected,
    },
    crd::{ErrorComponent, ErrorEvent, ErrorSeverity, EvidenceRef, ResourceHealthCount},
    models::{compute_fingerprint, make_error_id, ErrorRecord, PvcSummary},
};

pub fn collect_storage(
    pvcs: &[PersistentVolumeClaim],
    namespaces: &[String],
    event_index: &HashMap<EventKey, Vec<ErrorEvent>>,
    now: &str,
    errors: &mut Vec<ErrorRecord>,
) -> (Vec<PvcSummary>, ResourceHealthCount) {
    let mut summaries = Vec::new();
    let mut health = ResourceHealthCount::default();

    for pvc in pvcs {
        let ns = pvc.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, namespaces) {
            continue;
        }
        let name = pvc.name_any();
        let phase = pvc
            .status
            .as_ref()
            .and_then(|s| s.phase.clone())
            .unwrap_or_else(|| "Unknown".to_string());
        let healthy = phase == "Bound";

        if healthy {
            health.healthy += 1;
        } else {
            health.unhealthy += 1;
            let sev = if phase == "Lost" {
                ErrorSeverity::Critical
            } else {
                ErrorSeverity::Warning
            };
            let events = lookup_events(event_index, "PersistentVolumeClaim", Some(&ns), &name);
            let symptom = format!("PVC is in phase {phase}");
            errors.push(ErrorRecord {
                id: make_error_id("pvc", Some(&ns), &name, "unhealthy"),
                severity: sev,
                component: ErrorComponent::Storage,
                namespace: Some(ns.clone()),
                resource_kind: "PersistentVolumeClaim".to_string(),
                resource_name: name.clone(),
                timestamp: now.to_string(),
                symptom: symptom.clone(),
                events,
                log_snippet: None,
                suggested_commands: vec![
                    format!("kubectl describe pvc {name} -n {ns}"),
                    "kubectl get storageclass".to_string(),
                ],
                fingerprint: Some(compute_fingerprint(&[
                    "PersistentVolumeClaim",
                    &ns,
                    &name,
                    "unhealthy",
                ])),
                first_seen: None,
                last_seen: None,
                occurrences: None,
                resolved_at: None,
                status: None,
                confidence: Some(92),
                impact: Some(
                    "Pods mounting this PVC cannot start or may lose storage access".to_string(),
                ),
                evidence_refs: vec![EvidenceRef {
                    kind: "Phase".to_string(),
                    summary: symptom,
                    timestamp: Some(now.to_string()),
                }],
                related_resources: Vec::new(),
                recommended_actions: vec![format!(
                    "Verify StorageClass and provisioner events for PVC {ns}/{name}"
                )],
                runbook_url: None,
            });
        }

        let capacity = pvc
            .status
            .as_ref()
            .and_then(|s| s.capacity.as_ref())
            .and_then(|m| m.get("storage"))
            .map(|q| q.0.clone());

        summaries.push(PvcSummary {
            namespace: ns,
            name,
            phase,
            storage_class: pvc.spec.as_ref().and_then(|s| s.storage_class_name.clone()),
            capacity,
            healthy,
        });
    }

    (summaries, health)
}
