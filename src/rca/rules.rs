use crate::{
    crd::RootCauseCandidate,
    models::{ErrorRecord, MonitorSnapshot},
};

pub struct RcaEvaluation {
    pub candidates: Vec<RootCauseCandidate>,
    pub alternative_hypotheses: Vec<String>,
    pub recommended_actions: Vec<String>,
    pub suggested_checks: Vec<String>,
}

/// Evaluate deterministic causal rules against a group of related findings and cluster snapshot.
pub fn evaluate_causal_rules(group: &[&ErrorRecord], snapshot: &MonitorSnapshot) -> RcaEvaluation {
    let mut candidates: Vec<RootCauseCandidate> = Vec::new();
    let mut alternatives: Vec<String> = Vec::new();
    let mut actions: Vec<String> = Vec::new();
    let mut checks: Vec<String> = Vec::new();

    for f in group {
        for cmd in &f.suggested_commands {
            if !checks.contains(cmd) {
                checks.push(cmd.clone());
            }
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
                        summary: format!("Pod Pending because PVC(s) [{}] are not Bound", unbound_pvcs.join(", ")),
                        explanation: "The Pod cannot be scheduled or start until its PersistentVolumeClaim binds to a PersistentVolume.".to_string(),
                        confidence: 95,
                        evidence: vec![
                            format!("Pod {ns}/{} is Pending", f.resource_name),
                            format!("Unbound PVC(s): {}", unbound_pvcs.join(", ")),
                        ],
                    });
                    actions.push(
                        "Verify StorageClass availability and dynamic provisioner logs".to_string(),
                    );
                    alternatives.push(
                        "Insufficient node CPU/memory or node selector/taint mismatch".to_string(),
                    );
                }
            }
        }
    }

    // Rule 2: Node pressure or NotReady causing Pod Evicted/Failed/Pending
    let unhealthy_nodes: Vec<_> = snapshot
        .nodes
        .iter()
        .filter(|n| !n.ready || !n.conditions.is_empty())
        .collect();
    if !unhealthy_nodes.is_empty() {
        for f in group {
            if f.resource_kind == "Pod"
                && (f.symptom.contains("Evicted") || f.symptom.contains("NotReady"))
            {
                let node_names: Vec<String> =
                    unhealthy_nodes.iter().map(|n| n.name.clone()).collect();
                candidates.push(RootCauseCandidate {
                    rule_id: "node-pressure-eviction".to_string(),
                    summary: format!("Node pressure/NotReady on [{}] triggered Pod disruption", node_names.join(", ")),
                    explanation: "Kubelet evicts or stops scheduling pods when nodes experience MemoryPressure, DiskPressure, PIDPressure, or NotReady.".to_string(),
                    confidence: 92,
                    evidence: unhealthy_nodes
                        .iter()
                        .map(|n| format!("Node {} conditions: {:?}", n.name, n.conditions))
                        .collect(),
                });
                actions.push(
                    "Free disk/memory on affected nodes or cordon/drain degraded nodes".to_string(),
                );
            }
        }
    }

    // Rule 3: CrashLoopBackOff / OOMKilled / Config error / Log error
    for f in group {
        if f.resource_kind == "Pod"
            && (f.symptom.contains("CrashLoopBackOff")
                || f.symptom.contains("OOMKilled")
                || f.symptom.contains("CreateContainerConfigError")
                || f.symptom.contains("ImagePullBackOff")
                || f.symptom.contains("ErrImagePull")
                || f.symptom.contains("exit code"))
        {
            let mut evidence = vec![f.symptom.clone()];
            if let Some(snippet) = &f.log_snippet {
                if let Some(line) = snippet.lines().find(|l| !l.starts_with('[')) {
                    evidence.push(format!("Log: {line}"));
                }
            }
            let (rule_id, summary, explanation, conf) = if f.symptom.contains("OOMKilled") {
                (
                    "pod-oomkilled",
                    "Container exceeded memory limit (OOMKilled / Exit Code 137)".to_string(),
                    "The Linux kernel OOM killer terminated the container because its memory usage exceeded the configured cgroup limit.".to_string(),
                    96,
                )
            } else if f.symptom.contains("ImagePullBackOff") || f.symptom.contains("ErrImagePull") {
                (
                    "pod-image-pull",
                    "Container image pull failed (ImagePullBackOff / ErrImagePull)".to_string(),
                    "Kubelet could not pull the container image due to an invalid tag, registry outage, or missing imagePullSecrets.".to_string(),
                    95,
                )
            } else if f.symptom.contains("CreateContainerConfigError") {
                (
                    "pod-config-error",
                    "Container startup blocked by missing ConfigMap or Secret reference".to_string(),
                    "Kubernetes could not resolve an envFrom, env valueFrom, or volume reference required to start the container.".to_string(),
                    95,
                )
            } else {
                (
                    "pod-crashloop-app-error",
                    "Container crashing repeatedly at startup or runtime".to_string(),
                    "The container process exited with a non-zero exit code; check previous container logs for panics, connection failures, or misconfiguration.".to_string(),
                    88,
                )
            };

            candidates.push(RootCauseCandidate {
                rule_id: rule_id.to_string(),
                summary,
                explanation,
                confidence: conf,
                evidence,
            });
            actions.push(
                "Inspect container previous logs and pod spec resource limits/env references"
                    .to_string(),
            );
            alternatives
                .push("Downstream dependency outage (DB/API) causing startup failure".to_string());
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
                    93,
                    format!(
                        "{} {} is unavailable due to underlying Pod failure(s)",
                        f.resource_kind, f.resource_name
                    ),
                    "Workload replicas cannot become Ready because managed Pods are failing health checks, crashing, or stuck Pending.".to_string(),
                )
            } else {
                (
                    80,
                    format!("{} {} has insufficient ready replicas", f.resource_kind, f.resource_name),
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
            actions.push("Inspect ReplicaSet/Pod events and recent rollout revision".to_string());
        }
    }

    // Rule 5: Service unhealthy (0 Ready Endpoints)
    for f in group {
        if f.resource_kind == "Service" {
            let has_pod_failure = group.iter().any(|p| p.resource_kind == "Pod");
            let (summary, conf) = if has_pod_failure {
                (
                    format!(
                        "Service {} has 0 Ready Endpoints because backend Pods are unhealthy",
                        f.resource_name
                    ),
                    92,
                )
            } else {
                (
                    format!("Service {} has 0 Ready Endpoints (likely selector mismatch or no matching Pods)", f.resource_name),
                    88,
                )
            };
            candidates.push(RootCauseCandidate {
                rule_id: "service-no-endpoints".to_string(),
                summary,
                explanation: "Services only route to Pods whose labels match spec.selector AND pass readiness probes.".to_string(),
                confidence: conf,
                evidence: vec![f.symptom.clone()],
            });
            actions.push(
                "Compare Service spec.selector labels with target Pod metadata.labels".to_string(),
            );
            alternatives.push("Target Pods exist but are failing readinessProbe".to_string());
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
            actions.push(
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
            actions.push("Check kubectl get storageclass and PVC events".to_string());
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
            actions.push("Inspect logs of failed Job pods".to_string());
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

    candidates.sort_by_key(|a| std::cmp::Reverse(a.confidence));

    RcaEvaluation {
        candidates,
        alternative_hypotheses: alternatives,
        recommended_actions: actions,
        suggested_checks: checks,
    }
}
