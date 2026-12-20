use std::{collections::HashMap, sync::atomic::Ordering};

use k8s_openapi::api::core::v1::Node;
use kube::{
    api::{DynamicObject, ListParams},
    core::GroupVersionKind,
    discovery::ApiResource,
    Api, Client, ResourceExt,
};
use tracing::debug;

use crate::{
    collectors::events::{lookup_events, EventKey},
    crd::{ErrorComponent, ErrorEvent, ErrorSeverity, EvidenceRef, ResourceHealthCount},
    k8s::{retry_k8s, DEFAULT_K8S_REQUEST_TIMEOUT},
    metrics::MetricsRegistry,
    models::{compute_fingerprint, make_error_id, ErrorRecord, NodeSummary, NodeTaintSummary},
};

/// Optional node CPU/memory metrics fetched from `metrics.k8s.io/v1beta1`.
/// Returns `(metrics_map, metrics_available)`.
pub async fn fetch_node_metrics(
    client: &Client,
    metrics: &MetricsRegistry,
) -> (HashMap<String, (Option<String>, Option<String>)>, bool) {
    let mut map = HashMap::new();
    let gvk = GroupVersionKind::gvk("metrics.k8s.io", "v1beta1", "NodeMetrics");
    let ar = ApiResource::from_gvk(&gvk);
    let api: Api<DynamicObject> = Api::all_with(client.clone(), &ar);

    let lp = ListParams::default();
    metrics
        .k8s_api_requests_total
        .fetch_add(1, Ordering::Relaxed);
    match retry_k8s("list_node_metrics", DEFAULT_K8S_REQUEST_TIMEOUT, 0, || {
        api.list(&lp)
    })
    .await
    {
        Ok(list) => {
            for item in list.items {
                let name = item.name_any();
                let cpu = item
                    .data
                    .pointer("/usage/cpu")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let mem = item
                    .data
                    .pointer("/usage/memory")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                map.insert(name, (cpu, mem));
            }
            (map, true)
        }
        Err(err) => {
            debug!(error = %err, "metrics.k8s.io unavailable or unauthorized; skipping node usage metrics");
            (map, false)
        }
    }
}

pub fn collect_nodes(
    nodes: &[Node],
    node_metrics: &HashMap<String, (Option<String>, Option<String>)>,
    event_index: &HashMap<EventKey, Vec<ErrorEvent>>,
    now: &str,
    errors: &mut Vec<ErrorRecord>,
) -> (Vec<NodeSummary>, ResourceHealthCount) {
    let mut summaries = Vec::with_capacity(nodes.len());
    let mut health = ResourceHealthCount::default();

    for node in nodes {
        let name = node.name_any();
        let status = node.status.as_ref();
        let conditions = status.and_then(|s| s.conditions.as_ref());

        let mut ready = false;
        let mut cond_labels = Vec::new();
        let mut pressure_issues = Vec::new();

        if let Some(conds) = conditions {
            for c in conds {
                if c.type_ == "Ready" {
                    ready = c.status == "True";
                    if !ready {
                        cond_labels.push(format!("Ready={}", c.status));
                    }
                } else if matches!(
                    c.type_.as_str(),
                    "MemoryPressure" | "DiskPressure" | "PIDPressure" | "NetworkUnavailable"
                ) && c.status == "True"
                {
                    cond_labels.push(c.type_.clone());
                    pressure_issues.push(format!(
                        "{}: {}",
                        c.type_,
                        c.message.as_deref().unwrap_or("True")
                    ));
                }
            }
        }

        if ready && pressure_issues.is_empty() {
            health.healthy += 1;
        } else {
            health.unhealthy += 1;
        }

        if !ready {
            let events = lookup_events(event_index, "Node", None, &name);
            errors.push(ErrorRecord {
                id: make_error_id("node", None, &name, "not-ready"),
                severity: ErrorSeverity::Critical,
                component: ErrorComponent::Node,
                namespace: None,
                resource_kind: "Node".to_string(),
                resource_name: name.clone(),
                timestamp: now.to_string(),
                symptom: "Node is NotReady".to_string(),
                events,
                log_snippet: None,
                suggested_commands: vec![
                    format!("kubectl describe node {name}"),
                    format!(
                        "kubectl get pods --all-namespaces --field-selector spec.nodeName={name}"
                    ),
                ],
                fingerprint: Some(compute_fingerprint(&[
                    "Node",
                    "cluster",
                    &name,
                    "not-ready",
                ])),
                first_seen: None,
                last_seen: None,
                occurrences: None,
                resolved_at: None,
                status: None,
                confidence: Some(95),
                impact: Some(
                    "Pods scheduled on this node may become unreachable or evicted".to_string(),
                ),
                evidence_refs: vec![EvidenceRef {
                    kind: "Condition".to_string(),
                    summary: "Ready=False/Unknown".to_string(),
                    timestamp: Some(now.to_string()),
                }],
                related_resources: Vec::new(),
                recommended_actions: vec![format!(
                    "Check kubelet and container runtime status on node {name}"
                )],
                runbook_url: None,
            });
        }

        if !pressure_issues.is_empty() {
            let events = lookup_events(event_index, "Node", None, &name);
            let symptom = pressure_issues.join("; ");
            errors.push(ErrorRecord {
                id: make_error_id("node", None, &name, "pressure"),
                severity: ErrorSeverity::Warning,
                component: ErrorComponent::Node,
                namespace: None,
                resource_kind: "Node".to_string(),
                resource_name: name.clone(),
                timestamp: now.to_string(),
                symptom: symptom.clone(),
                events,
                log_snippet: None,
                suggested_commands: vec![
                    format!("kubectl describe node {name}"),
                    format!("kubectl top node {name}"),
                ],
                fingerprint: Some(compute_fingerprint(&["Node", "cluster", &name, "pressure"])),
                first_seen: None,
                last_seen: None,
                occurrences: None,
                resolved_at: None,
                status: None,
                confidence: Some(90),
                impact: Some("Node resource pressure may trigger pod evictions".to_string()),
                evidence_refs: vec![EvidenceRef {
                    kind: "Condition".to_string(),
                    summary: symptom,
                    timestamp: Some(now.to_string()),
                }],
                related_resources: Vec::new(),
                recommended_actions: vec![format!(
                    "Inspect resource consumers on node {name} and reclaim disk/memory"
                )],
                runbook_url: None,
            });
        }

        let cap = status.and_then(|s| s.capacity.as_ref());
        let alloc = status.and_then(|s| s.allocatable.as_ref());
        let (cpu_usage, memory_usage) = node_metrics.get(&name).cloned().unwrap_or((None, None));
        let unschedulable = node
            .spec
            .as_ref()
            .and_then(|s| s.unschedulable)
            .unwrap_or(false);
        let labels = node.metadata.labels.clone().unwrap_or_default();
        let taints = node
            .spec
            .as_ref()
            .and_then(|s| s.taints.as_ref())
            .map(|list| {
                list.iter()
                    .map(|t| NodeTaintSummary {
                        key: t.key.clone(),
                        value: t.value.clone(),
                        effect: t.effect.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();

        summaries.push(NodeSummary {
            name,
            ready,
            conditions: cond_labels,
            cpu_capacity: cap
                .and_then(|m| m.get("cpu"))
                .map(|q| q.0.clone())
                .unwrap_or_else(|| "-".to_string()),
            memory_capacity: cap
                .and_then(|m| m.get("memory"))
                .map(|q| q.0.clone())
                .unwrap_or_else(|| "-".to_string()),
            cpu_allocatable: alloc
                .and_then(|m| m.get("cpu"))
                .map(|q| q.0.clone())
                .unwrap_or_else(|| "-".to_string()),
            memory_allocatable: alloc
                .and_then(|m| m.get("memory"))
                .map(|q| q.0.clone())
                .unwrap_or_else(|| "-".to_string()),
            cpu_usage,
            memory_usage,
            unschedulable,
            labels,
            taints,
        });
    }

    (summaries, health)
}
