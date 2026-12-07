use std::collections::HashMap;

use crate::{
    crd::{ErrorComponent, RootCauseCandidate},
    models::{ErrorRecord, MonitorSnapshot},
};

pub struct RcaEvaluation {
    pub candidates: Vec<RootCauseCandidate>,
    pub alternative_hypotheses: Vec<String>,
    pub recommended_actions: Vec<String>,
    pub suggested_checks: Vec<String>,
}

fn push_unique(target: &mut Vec<String>, value: String) {
    if !target.contains(&value) {
        target.push(value);
    }
}

/// Evaluate deterministic causal rules against a group of related findings and cluster snapshot.
pub fn evaluate_causal_rules(group: &[&ErrorRecord], snapshot: &MonitorSnapshot) -> RcaEvaluation {
    let mut candidates: Vec<RootCauseCandidate> = Vec::new();
    let mut alternatives: Vec<String> = Vec::new();
    let mut actions: Vec<String> = Vec::new();
    let mut checks: Vec<String> = Vec::new();

    for f in group {
        for cmd in &f.suggested_commands {
            push_unique(&mut checks, cmd.clone());
        }
    }

    // Rule 1: Pod Pending due to PVC not Bound
    for f in group {
        if f.resource_kind == "Pod" && f.symptom.contains("Pending") {
            let ns = f.namespace.as_deref().unwrap_or("default");
            if let Some(pod) = snapshot
                .pods
                .iter()
                .find(|p| p.namespace == ns && p.name == f.resource_name)
            {
                let unbound_pvcs: Vec<&str> = pod
                    .pvc_refs
                    .iter()
                    .filter_map(|pvc_name| {
                        snapshot
                            .pvcs
                            .iter()
                            .find(|p| p.namespace == ns && &p.name == pvc_name && !p.healthy)
                            .map(|p| p.name.as_str())
                    })
                    .collect();

                if !unbound_pvcs.is_empty() {
                    candidates.push(RootCauseCandidate {
                        rule_id: "pod-pending-pvc".to_string(),
                        summary: format!(
                            "Pod Pending because PVC(s) [{}] are not Bound",
                            unbound_pvcs.join(", ")
                        ),
                        explanation: "The Pod cannot be scheduled or start until its PersistentVolumeClaim binds to a PersistentVolume.".to_string(),
                        confidence: 95,
                        evidence: vec![
                            format!("Pod {ns}/{} is Pending", f.resource_name),
                            format!("Unbound PVC(s): {}", unbound_pvcs.join(", ")),
                        ],
                    });
                    push_unique(
                        &mut actions,
                        "Verify StorageClass availability and dynamic provisioner logs".to_string(),
                    );
                    push_unique(
                        &mut alternatives,
                        "Insufficient node CPU/memory or node selector/taint mismatch".to_string(),
                    );
                }
            }
        }
    }

    // Rule 2: Node pressure or NotReady on the Pod's scheduled Node
    for f in group {
        if f.resource_kind == "Pod"
            && (f.symptom.contains("Evicted")
                || f.symptom.contains("NotReady")
                || f.symptom.contains("Pod Failed"))
        {
            let ns = f.namespace.as_deref().unwrap_or("default");
            let scheduled_node = snapshot
                .pods
                .iter()
                .find(|p| p.namespace == ns && p.name == f.resource_name)
                .and_then(|p| p.node_name.as_deref());

            if let Some(node_name) = scheduled_node {
                if let Some(node) = snapshot
                    .nodes
                    .iter()
                    .find(|n| n.name == node_name && (!n.ready || !n.conditions.is_empty()))
                {
                    candidates.push(RootCauseCandidate {
                        rule_id: "node-pressure-eviction".to_string(),
                        summary: format!(
                            "Node pressure/NotReady on [{}] triggered Pod disruption",
                            node.name
                        ),
                        explanation: "Kubelet evicts or stops scheduling pods when nodes experience MemoryPressure, DiskPressure, PIDPressure, or NotReady.".to_string(),
                        confidence: 92,
                        evidence: vec![
                            format!("Pod {ns}/{} scheduled on {}", f.resource_name, node.name),
                            format!(
                                "Node {} ready={}, conditions={:?}",
                                node.name, node.ready, node.conditions
                            ),
                        ],
                    });
                    push_unique(
                        &mut actions,
                        "Free disk/memory on affected nodes or cordon/drain degraded nodes"
                            .to_string(),
                    );
                }
            }
        }
    }

    // Rule 3: CrashLoopBackOff / OOMKilled / Config error / Probe / Failed / Log error
    for f in group {
        if f.resource_kind == "Pod"
            && (f.symptom.contains("CrashLoopBackOff")
                || f.symptom.contains("OOMKilled")
                || f.symptom.contains("CreateContainerConfigError")
                || f.symptom.contains("CreateContainerError")
                || f.symptom.contains("ImagePullBackOff")
                || f.symptom.contains("ErrImagePull")
                || f.symptom.contains("InvalidImageName")
                || f.symptom.contains("exit code")
                || f.symptom.contains("Probe Unhealthy")
                || f.symptom.contains("Containers not ready")
                || f.symptom.contains("Pod Failed")
                || f.symptom.contains("DeadlineExceeded")
                || f.component == ErrorComponent::Logs)
        {
            let mut evidence = vec![format!("{}: {}", f.resource_name, f.symptom)];
            if let Some(snippet) = &f.log_snippet {
                if let Some(line) = snippet
                    .lines()
                    .find(|l| !l.trim().is_empty() && !l.starts_with('['))
                {
                    evidence.push(format!("Log: {line}"));
                }
            }
            let (rule_id, summary, explanation, conf, action, alt) = if f
                .symptom
                .contains("OOMKilled")
            {
                (
                        "pod-oomkilled",
                        "Container exceeded memory limit (OOMKilled / Exit Code 137)".to_string(),
                        "The Linux kernel OOM killer terminated the container because its memory usage exceeded the configured cgroup limit.".to_string(),
                        96,
                        "Increase container memory limits or inspect memory allocation profile",
                        "Downstream workload spike or memory leak inside application",
                    )
            } else if f.symptom.contains("ImagePullBackOff")
                || f.symptom.contains("ErrImagePull")
                || f.symptom.contains("InvalidImageName")
            {
                (
                        "pod-image-pull",
                        "Container image pull failed (ImagePullBackOff / ErrImagePull)".to_string(),
                        "Kubelet could not pull the container image due to an invalid tag, registry outage, or missing imagePullSecrets.".to_string(),
                        95,
                        "Verify container image repository, tag, and imagePullSecrets",
                        "Registry rate limit or temporary network outage from node",
                    )
            } else if f.symptom.contains("CreateContainerConfigError")
                || f.symptom.contains("CreateContainerError")
            {
                (
                        "pod-config-error",
                        "Container startup blocked by missing ConfigMap or Secret reference"
                            .to_string(),
                        "Kubernetes could not resolve an envFrom, env valueFrom, or volume reference required to start the container.".to_string(),
                        95,
                        "Ensure referenced ConfigMaps and Secrets exist in the pod namespace",
                        "Invalid container command, securityContext, or mount subPath",
                    )
            } else if f.symptom.contains("Probe Unhealthy")
                || f.symptom.contains("Containers not ready")
            {
                (
                        "pod-probe-unhealthy",
                        "Container readiness or liveness probe failing".to_string(),
                        "The container is running but failing health probes or failing to reach Ready state past the startup grace period.".to_string(),
                        89,
                        "Inspect probe endpoint, port, initialDelaySeconds, and container logs",
                        "Slow dependency initialization delaying readiness",
                    )
            } else if f.symptom.contains("Pod Failed") || f.symptom.contains("DeadlineExceeded") {
                (
                        "pod-failed",
                        "Pod terminated in Failed state".to_string(),
                        "The Pod exited with failure or exceeded activeDeadlineSeconds before completing.".to_string(),
                        90,
                        "Inspect pod events, termination reason, and container logs",
                        "Cluster resource pressure or deadline constraint",
                    )
            } else if f.component == ErrorComponent::Logs {
                (
                        "pod-log-error",
                        "Application error pattern detected in container logs".to_string(),
                        "Container logs matched configured error signatures (e.g. panic, Fatal, ECONNREFUSED, HTTP 5xx, timeout).".to_string(),
                        84,
                        "Inspect matching container logs and downstream service connectivity",
                        "Transient upstream dependency error logged during normal retry",
                    )
            } else {
                (
                        "pod-crashloop-app-error",
                        "Container crashing repeatedly at startup or runtime".to_string(),
                        "The container process exited with a non-zero exit code; check previous container logs for panics, connection failures, or misconfiguration.".to_string(),
                        90,
                        "Inspect container previous logs and pod spec resource limits/env references",
                        "Downstream dependency outage (DB/API) causing startup failure",
                    )
            };

            candidates.push(RootCauseCandidate {
                rule_id: rule_id.to_string(),
                summary,
                explanation,
                confidence: conf,
                evidence,
            });
            push_unique(&mut actions, action.to_string());
            push_unique(&mut alternatives, alt.to_string());
        }
    }

    // Rule 4: Deployment / StatefulSet / DaemonSet unavailable due to Pod failures
    for f in group {
        if matches!(
            f.resource_kind.as_str(),
            "Deployment" | "StatefulSet" | "DaemonSet"
        ) {
            let pod_failures: Vec<String> = group
                .iter()
                .filter(|p| p.resource_kind == "Pod")
                .map(|p| format!("{}: {}", p.resource_name, p.symptom))
                .collect();
            let (conf, summary, explanation) = if !pod_failures.is_empty() {
                (
                    85,
                    format!(
                        "{} {} is unavailable due to underlying Pod failure(s)",
                        f.resource_kind, f.resource_name
                    ),
                    "Workload replicas cannot become Ready because managed Pods are failing health checks, crashing, or stuck Pending.".to_string(),
                )
            } else {
                (
                    80,
                    format!(
                        "{} {} has insufficient ready replicas",
                        f.resource_kind, f.resource_name
                    ),
                    "Desired replica count is not met; inspect ReplicaSet events and Pod scheduling status.".to_string(),
                )
            };
            let mut evidence = vec![f.symptom.clone()];
            evidence.extend(pod_failures);
            candidates.push(RootCauseCandidate {
                rule_id: "workload-unavailable".to_string(),
                summary,
                explanation,
                confidence: conf,
                evidence,
            });
            push_unique(
                &mut actions,
                "Inspect ReplicaSet/Pod events and recent rollout revision".to_string(),
            );
        }
    }

    // Rule 5: Service unhealthy (0 Ready Endpoints)
    for f in group {
        if f.resource_kind == "Service" {
            let ns = f.namespace.as_deref().unwrap_or("default");
            let svc_summary = snapshot
                .services
                .iter()
                .find(|s| s.namespace == ns && s.name == f.resource_name);
            let unhealthy_pods: Vec<String> = snapshot
                .pods
                .iter()
                .filter(|p| {
                    p.namespace == ns
                        && p.issue.is_some()
                        && (svc_summary
                            .map(|s| s.target_pods.contains(&p.name))
                            .unwrap_or(false)
                            || p.name.starts_with(&format!("{}-", f.resource_name))
                            || p.owner_name.as_deref() == Some(f.resource_name.as_str()))
                })
                .map(|p| format!("{}: {}", p.name, p.issue.as_deref().unwrap_or("unhealthy")))
                .collect();

            let mut evidence = vec![f.symptom.clone()];
            let (summary, conf) = if !unhealthy_pods.is_empty() {
                evidence.extend(unhealthy_pods);
                (
                    format!(
                        "Service {} has 0 Ready Endpoints because backend Pods are unhealthy",
                        f.resource_name
                    ),
                    92,
                )
            } else {
                (
                    format!(
                        "Service {} has 0 Ready Endpoints (likely selector mismatch or no matching Pods)",
                        f.resource_name
                    ),
                    88,
                )
            };
            candidates.push(RootCauseCandidate {
                rule_id: "service-no-endpoints".to_string(),
                summary,
                explanation: "Services only route to Pods whose labels match spec.selector AND pass readiness probes.".to_string(),
                confidence: conf,
                evidence,
            });
            push_unique(
                &mut actions,
                "Compare Service spec.selector labels with target Pod metadata.labels".to_string(),
            );
            push_unique(
                &mut alternatives,
                "Target Pods exist but are failing readinessProbe".to_string(),
            );
        }
    }

    // Rule 6: Ingress backend invalid
    for f in group {
        if f.resource_kind == "Ingress" {
            candidates.push(RootCauseCandidate {
                rule_id: "ingress-broken-backend".to_string(),
                summary: format!("Ingress {} points to missing Service or port", f.resource_name),
                explanation: "Ingress rules reference a Service name or port that does not exist in the same namespace.".to_string(),
                confidence: 92,
                evidence: vec![f.symptom.clone()],
            });
            push_unique(
                &mut actions,
                "Update Ingress backend service name/port or create the missing Service"
                    .to_string(),
            );
        }
    }

    // Rule 7: PVC Pending/Lost
    for f in group {
        if f.resource_kind == "PersistentVolumeClaim"
            && !candidates.iter().any(|c| c.rule_id == "pod-pending-pvc")
        {
            candidates.push(RootCauseCandidate {
                rule_id: "pvc-provisioning-failed".to_string(),
                summary: format!("PVC {} failed to bind ({})", f.resource_name, f.symptom),
                explanation: "Dynamic volume provisioning or static PV binding failed; verify StorageClass name and CSI provisioner.".to_string(),
                confidence: 91,
                evidence: vec![f.symptom.clone()],
            });
            push_unique(
                &mut actions,
                "Check kubectl get storageclass and PVC events".to_string(),
            );
        }
    }

    // Rule 8: Job failed
    for f in group {
        if f.resource_kind == "Job" {
            candidates.push(RootCauseCandidate {
                rule_id: "job-failed".to_string(),
                summary: format!("Job {} failed to complete", f.resource_name),
                explanation: "Job pods exited with errors or exceeded backoffLimit.".to_string(),
                confidence: 90,
                evidence: vec![f.symptom.clone()],
            });
            push_unique(&mut actions, "Inspect logs of failed Job pods".to_string());
        }
    }

    // Rule 9: Node NotReady or pressure conditions
    for f in group {
        if f.resource_kind == "Node" {
            let (rule_id, summary, explanation, conf, action) = if f.symptom.contains("NotReady") {
                (
                    "node-not-ready",
                    format!("Node {} is NotReady", f.resource_name),
                    "Kubelet on the node stopped reporting Ready status to the API server."
                        .to_string(),
                    95,
                    "Inspect kubelet service, container runtime, and node network health",
                )
            } else {
                (
                    "node-pressure",
                    format!("Node {} experiencing resource pressure", f.resource_name),
                    "Node reported MemoryPressure, DiskPressure, PIDPressure, or NetworkUnavailable condition.".to_string(),
                    90,
                    "Reclaim disk/memory on node or cordon/drain overloaded workloads",
                )
            };
            candidates.push(RootCauseCandidate {
                rule_id: rule_id.to_string(),
                summary,
                explanation,
                confidence: conf,
                evidence: vec![f.symptom.clone()],
            });
            push_unique(&mut actions, action.to_string());
        }
    }

    // Rule 12: OOMKilled (Exit code 137 / Out of memory)
    for f in group {
        let events_text = f
            .events
            .iter()
            .map(|e| format!("{} {}", e.reason, e.message))
            .collect::<Vec<_>>()
            .join(" ");
        let log_text = f.log_snippet.as_deref().unwrap_or("");
        let combined = format!("{} {} {}", f.symptom, events_text, log_text).to_ascii_lowercase();
        if combined.contains("oomkilled")
            || combined.contains("exit code 137")
            || combined.contains("out of memory")
        {
            candidates.push(RootCauseCandidate {
                rule_id: "pod-oom-killed".to_string(),
                summary: format!(
                    "Container OOMKilled (exit 137) on {}/{}",
                    f.resource_kind, f.resource_name
                ),
                explanation: "The Linux kernel OOM killer terminated the container because it exceeded its memory limit (or node memory was exhausted).".to_string(),
                confidence: 96,
                evidence: vec![f.symptom.clone()],
            });
            push_unique(
                &mut actions,
                "Increase resources.limits.memory or profile application memory usage for leaks"
                    .to_string(),
            );
            push_unique(
                &mut alternatives,
                "JVM/Node/Python heap limit not tuned to container cgroup memory limit".to_string(),
            );
        }

        // Rule 13: CoreDNS / DNS Resolution Failure
        if combined.contains("nxdomain")
            || combined.contains("temporary failure in name resolution")
            || combined.contains("could not resolve")
            || combined.contains("i/o timeout") && combined.contains(":53")
            || (f.resource_name.contains("coredns") && f.resource_kind == "Pod")
        {
            candidates.push(RootCauseCandidate {
                rule_id: "coredns-dns-failure".to_string(),
                summary: "Cluster DNS / CoreDNS resolution failure".to_string(),
                explanation: "Workloads are failing DNS lookups or CoreDNS pods are unhealthy, breaking service discovery and external calls.".to_string(),
                confidence: 90,
                evidence: vec![f.symptom.clone()],
            });
            push_unique(
                &mut actions,
                "Check kube-system/coredns pods, kube-dns Endpoints, and /etc/resolv.conf ndots"
                    .to_string(),
            );
        }

        // Rule 14: Ephemeral Storage / Disk Pressure
        if combined.contains("diskpressure")
            || combined.contains("ephemeral-storage")
            || combined.contains("no space left on device")
        {
            candidates.push(RootCauseCandidate {
                rule_id: "ephemeral-storage-pressure".to_string(),
                summary: format!(
                    "Ephemeral storage or disk pressure affecting {}",
                    f.resource_name
                ),
                explanation: "Container exceeded ephemeral-storage limits or the underlying node is out of disk space.".to_string(),
                confidence: 92,
                evidence: vec![f.symptom.clone()],
            });
            push_unique(
                &mut actions,
                "Prune unused container images/logs or increase resources.limits.ephemeral-storage"
                    .to_string(),
            );
        }
    }

    // Fallback candidate if no specific rule matched
    if candidates.is_empty() {
        if let Some(first) = group.first() {
            candidates.push(RootCauseCandidate {
                rule_id: "generic-cluster-fault".to_string(),
                summary: first.symptom.clone(),
                explanation: format!(
                    "Detected {:?} fault on {}/{}.",
                    first.severity, first.resource_kind, first.resource_name
                ),
                confidence: 75,
                evidence: vec![first.symptom.clone()],
            });
        }
    }

    // Deduplicate candidates by rule_id, merging evidence and keeping highest confidence
    let mut merged: Vec<RootCauseCandidate> = Vec::new();
    let mut index_by_rule: HashMap<String, usize> = HashMap::new();
    for cand in candidates {
        if let Some(&idx) = index_by_rule.get(&cand.rule_id) {
            let existing = &mut merged[idx];
            if cand.confidence > existing.confidence {
                existing.confidence = cand.confidence;
                existing.summary = cand.summary;
                existing.explanation = cand.explanation;
            }
            for ev in cand.evidence {
                push_unique(&mut existing.evidence, ev);
            }
        } else {
            index_by_rule.insert(cand.rule_id.clone(), merged.len());
            merged.push(cand);
        }
    }

    merged.sort_by_key(|a| std::cmp::Reverse(a.confidence));

    RcaEvaluation {
        candidates: merged,
        alternative_hypotheses: alternatives,
        recommended_actions: actions,
        suggested_checks: checks,
    }
}
