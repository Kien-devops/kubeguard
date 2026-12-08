use std::collections::HashSet;

use chrono::{Duration, Utc};
use k8s_openapi::api::{
    batch::v1::Job,
    core::v1::{ConfigMap, PersistentVolumeClaim, Pod, Service},
};
use kube::ResourceExt;

use crate::{
    collectors::namespace_selected,
    crd::ErrorSeverity,
    models::{compute_fingerprint, HygieneCategory, HygieneFinding, MonitorSnapshot},
};

const SYSTEM_NAMESPACES: &[&str] = &["kube-system", "kube-public", "kube-node-lease"];

fn is_system_ns(ns: &str) -> bool {
    SYSTEM_NAMESPACES.contains(&ns)
}

fn pod_references_configmaps(pod: &Pod) -> HashSet<(String, String)> {
    let mut refs = HashSet::new();
    let ns = pod.namespace().unwrap_or_else(|| "default".to_string());
    let Some(spec) = &pod.spec else {
        return refs;
    };

    if let Some(vols) = &spec.volumes {
        for v in vols {
            if let Some(cm) = &v.config_map {
                refs.insert((ns.clone(), cm.name.clone()));
            }
            if let Some(proj) = &v.projected {
                if let Some(sources) = &proj.sources {
                    for s in sources {
                        if let Some(cm) = &s.config_map {
                            refs.insert((ns.clone(), cm.name.clone()));
                        }
                    }
                }
            }
        }
    }

    for c in spec
        .init_containers
        .iter()
        .flatten()
        .chain(spec.containers.iter())
    {
        if let Some(env_from) = &c.env_from {
            for ef in env_from {
                if let Some(cm) = &ef.config_map_ref {
                    refs.insert((ns.clone(), cm.name.clone()));
                }
            }
        }
        if let Some(envs) = &c.env {
            for e in envs {
                if let Some(cm_key) = e
                    .value_from
                    .as_ref()
                    .and_then(|vf| vf.config_map_key_ref.as_ref())
                {
                    refs.insert((ns.clone(), cm_key.name.clone()));
                }
            }
        }
    }
    refs
}

fn image_uses_latest_or_untagged(image: &str) -> bool {
    let without_digest = image.split('@').next().unwrap_or(image);
    let last_segment = without_digest.rsplit('/').next().unwrap_or(without_digest);
    match last_segment.split_once(':') {
        None => true,
        Some((_, tag)) => tag.is_empty() || tag == "latest",
    }
}

pub struct HygieneInputs<'a> {
    pub pods: &'a [Pod],
    pub pvcs: &'a [PersistentVolumeClaim],
    pub services: &'a [Service],
    pub configmaps: &'a [ConfigMap],
    pub jobs: &'a [Job],
}

/// Scan for orphaned resources, missing best practices, and security anti-patterns.
pub fn collect_hygiene(
    inputs: HygieneInputs<'_>,
    configured_namespaces: &[String],
) -> Vec<HygieneFinding> {
    let mut findings = Vec::new();
    let now = Utc::now();

    let mut mounted_pvcs: HashSet<(String, String)> = HashSet::new();
    let mut referenced_cms: HashSet<(String, String)> = HashSet::new();

    for pod in inputs.pods {
        let ns = pod.namespace().unwrap_or_else(|| "default".to_string());
        if let Some(spec) = &pod.spec {
            if let Some(vols) = &spec.volumes {
                for v in vols {
                    if let Some(pvc) = &v.persistent_volume_claim {
                        mounted_pvcs.insert((ns.clone(), pvc.claim_name.clone()));
                    }
                }
            }
        }
        referenced_cms.extend(pod_references_configmaps(pod));
    }

    // 1. Orphaned PVCs (not mounted by any Pod)
    for pvc in inputs.pvcs {
        let ns = pvc.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, configured_namespaces) {
            continue;
        }
        let name = pvc.name_any();
        if !mounted_pvcs.contains(&(ns.clone(), name.clone())) {
            findings.push(HygieneFinding {
                id: format!(
                    "hyg-{}",
                    &compute_fingerprint(&["orphan-pvc", &ns, &name])[..10]
                ),
                category: HygieneCategory::Orphaned,
                severity: ErrorSeverity::Warning,
                resource_kind: "PersistentVolumeClaim".to_string(),
                namespace: Some(ns.clone()),
                resource_name: name.clone(),
                issue: "Orphaned PVC is not mounted by any Pod".to_string(),
                recommendation:
                    "Verify if data is still needed or delete unused PVC to reclaim storage"
                        .to_string(),
                suggested_command: Some(format!("kubectl delete pvc {name} -n {ns}")),
            });
        }
    }

    // 2. Orphaned Services (selector matches 0 pods)
    for svc in inputs.services {
        let ns = svc.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, configured_namespaces) || is_system_ns(&ns) {
            continue;
        }
        let name = svc.name_any();
        if ns == "default" && name == "kubernetes" {
            continue;
        }
        let Some(selector) = svc.spec.as_ref().and_then(|s| s.selector.as_ref()) else {
            continue;
        };
        if selector.is_empty() {
            continue;
        }
        let matched = inputs.pods.iter().any(|p| {
            p.namespace().as_deref() == Some(ns.as_str())
                && p.metadata
                    .labels
                    .as_ref()
                    .map(|labels| selector.iter().all(|(k, v)| labels.get(k) == Some(v)))
                    .unwrap_or(false)
        });
        if !matched {
            findings.push(HygieneFinding {
                id: format!(
                    "hyg-{}",
                    &compute_fingerprint(&["orphan-svc", &ns, &name])[..10]
                ),
                category: HygieneCategory::Orphaned,
                severity: ErrorSeverity::Warning,
                resource_kind: "Service".to_string(),
                namespace: Some(ns.clone()),
                resource_name: name.clone(),
                issue: "Service selector matches 0 Pods in namespace".to_string(),
                recommendation: "Remove stale Service or fix pod selector labels".to_string(),
                suggested_command: Some(format!("kubectl delete svc {name} -n {ns}")),
            });
        }
    }

    // 3. Orphaned ConfigMaps
    for cm in inputs.configmaps {
        let ns = cm.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, configured_namespaces) || is_system_ns(&ns) {
            continue;
        }
        let name = cm.name_any();
        if name == "kube-root-ca.crt" || name.starts_with("istio-") {
            continue;
        }
        if !referenced_cms.contains(&(ns.clone(), name.clone())) {
            findings.push(HygieneFinding {
                id: format!(
                    "hyg-{}",
                    &compute_fingerprint(&["orphan-cm", &ns, &name])[..10]
                ),
                category: HygieneCategory::Orphaned,
                severity: ErrorSeverity::Warning,
                resource_kind: "ConfigMap".to_string(),
                namespace: Some(ns.clone()),
                resource_name: name.clone(),
                issue: "ConfigMap is not referenced by any Pod volume, env, or envFrom".to_string(),
                recommendation: "Delete unused ConfigMap if not consumed dynamically via API"
                    .to_string(),
                suggested_command: Some(format!("kubectl delete configmap {name} -n {ns}")),
            });
        }
    }

    // 4. Stale completed/failed Jobs older than 24h
    for job in inputs.jobs {
        let ns = job.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, configured_namespaces) || is_system_ns(&ns) {
            continue;
        }
        let name = job.name_any();
        let finished_at = job
            .status
            .as_ref()
            .and_then(|s| s.completion_time.as_ref().map(|t| t.0));
        if let Some(ts) = finished_at {
            if now - ts > Duration::hours(24) {
                findings.push(HygieneFinding {
                    id: format!(
                        "hyg-{}",
                        &compute_fingerprint(&["stale-job", &ns, &name])[..10]
                    ),
                    category: HygieneCategory::Orphaned,
                    severity: ErrorSeverity::Warning,
                    resource_kind: "Job".to_string(),
                    namespace: Some(ns.clone()),
                    resource_name: name.clone(),
                    issue: "Completed Job retained for > 24h".to_string(),
                    recommendation: "Set ttlSecondsAfterFinished or clean up finished Jobs"
                        .to_string(),
                    suggested_command: Some(format!("kubectl delete job {name} -n {ns}")),
                });
            }
        }
    }

    // 5. Pod Best-Practice & Security Checks
    for pod in inputs.pods {
        let ns = pod.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, configured_namespaces) || is_system_ns(&ns) {
            continue;
        }
        let name = pod.name_any();
        let phase = pod
            .status
            .as_ref()
            .and_then(|s| s.phase.as_deref())
            .unwrap_or("");
        if phase == "Succeeded" || phase == "Failed" {
            continue;
        }
        let is_job_pod = pod
            .metadata
            .owner_references
            .as_ref()
            .map(|refs| refs.iter().any(|r| r.kind == "Job"))
            .unwrap_or(false);

        let Some(spec) = &pod.spec else {
            continue;
        };

        let mut missing_limits = false;
        let mut uses_latest = false;
        let mut missing_probes = false;
        let mut is_privileged = false;

        for c in &spec.containers {
            let has_limits = c
                .resources
                .as_ref()
                .and_then(|r| r.limits.as_ref())
                .map(|l| !l.is_empty())
                .unwrap_or(false);
            if !has_limits {
                missing_limits = true;
            }
            if let Some(img) = c.image.as_deref() {
                if image_uses_latest_or_untagged(img) {
                    uses_latest = true;
                }
            }
            if !is_job_pod && (c.readiness_probe.is_none() || c.liveness_probe.is_none()) {
                missing_probes = true;
            }
            if c.security_context
                .as_ref()
                .and_then(|sc| sc.privileged)
                .unwrap_or(false)
            {
                is_privileged = true;
            }
        }

        if is_privileged {
            findings.push(HygieneFinding {
                id: format!(
                    "hyg-{}",
                    &compute_fingerprint(&["privileged", &ns, &name])[..10]
                ),
                category: HygieneCategory::Security,
                severity: ErrorSeverity::Critical,
                resource_kind: "Pod".to_string(),
                namespace: Some(ns.clone()),
                resource_name: name.clone(),
                issue: "Container runs with securityContext.privileged=true".to_string(),
                recommendation: "Drop privileged mode and grant only minimal Linux capabilities"
                    .to_string(),
                suggested_command: Some(format!("kubectl get pod {name} -n {ns} -o yaml")),
            });
        }
        if missing_limits {
            findings.push(HygieneFinding {
                id: format!(
                    "hyg-{}",
                    &compute_fingerprint(&["no-limits", &ns, &name])[..10]
                ),
                category: HygieneCategory::BestPractice,
                severity: ErrorSeverity::Warning,
                resource_kind: "Pod".to_string(),
                namespace: Some(ns.clone()),
                resource_name: name.clone(),
                issue: "One or more containers lack resources.limits (CPU/Memory)".to_string(),
                recommendation:
                    "Define CPU/memory requests and limits to prevent noisy-neighbor OOMs"
                        .to_string(),
                suggested_command: Some(format!("kubectl describe pod {name} -n {ns}")),
            });
        }
        if uses_latest {
            findings.push(HygieneFinding {
                id: format!(
                    "hyg-{}",
                    &compute_fingerprint(&["latest-tag", &ns, &name])[..10]
                ),
                category: HygieneCategory::BestPractice,
                severity: ErrorSeverity::Warning,
                resource_kind: "Pod".to_string(),
                namespace: Some(ns.clone()),
                resource_name: name.clone(),
                issue: "Container image uses :latest or omits an explicit version tag".to_string(),
                recommendation: "Pin an immutable image tag or digest for reproducible rollouts"
                    .to_string(),
                suggested_command: Some(format!(
                    "kubectl get pod {name} -n {ns} -o jsonpath='{{.spec.containers[*].image}}'"
                )),
            });
        }
        if missing_probes {
            findings.push(HygieneFinding {
                id: format!(
                    "hyg-{}",
                    &compute_fingerprint(&["no-probes", &ns, &name])[..10]
                ),
                category: HygieneCategory::BestPractice,
                severity: ErrorSeverity::Warning,
                resource_kind: "Pod".to_string(),
                namespace: Some(ns.clone()),
                resource_name: name.clone(),
                issue: "Container missing readinessProbe or livenessProbe".to_string(),
                recommendation:
                    "Configure readinessProbe and livenessProbe for safe zero-downtime rollouts"
                        .to_string(),
                suggested_command: Some(format!("kubectl describe pod {name} -n {ns}")),
            });
        }
    }

    findings
}

/// HA Placement, SPOF, and Node Resource Imbalance audit tailored for multi-node clusters.
pub fn collect_ha_hygiene(
    workloads: &[crate::models::WorkloadSummary],
    pods: &[crate::models::PodSummary],
    ingresses: &[crate::models::IngressSummary],
    nodes: &[crate::models::NodeSummary],
    replicaset_owners: &std::collections::HashMap<(String, String), String>,
    configured_namespaces: &[String],
) -> Vec<HygieneFinding> {
    let mut findings = Vec::new();
    let ready_nodes: Vec<&crate::models::NodeSummary> =
        nodes.iter().filter(|n| n.ready).collect();
    if ready_nodes.len() < 2 {
        return findings;
    }

    // Map (ns, workload_name) -> list of distinct nodes hosting its running pods
    let mut workload_pod_nodes: std::collections::HashMap<(String, String), Vec<String>> =
        std::collections::HashMap::new();
    for pod in pods {
        if pod.phase != "Running" {
            continue;
        }
        let Some(node_name) = pod.node_name.as_ref() else {
            continue;
        };
        let owner_wl = match (pod.owner_kind.as_deref(), pod.owner_name.as_deref()) {
            (Some("ReplicaSet"), Some(rs_name)) => replicaset_owners
                .get(&(pod.namespace.clone(), rs_name.to_string()))
                .cloned(),
            (Some("StatefulSet"), Some(sts_name)) => Some(sts_name.to_string()),
            _ => None,
        };
        if let Some(wl_name) = owner_wl {
            workload_pod_nodes
                .entry((pod.namespace.clone(), wl_name))
                .or_default()
                .push(node_name.clone());
        }
    }

    let ingress_namespaces: HashSet<&str> = ingresses.iter().map(|i| i.namespace.as_str()).collect();

    for wl in workloads {
        if !namespace_selected(&wl.namespace, configured_namespaces) {
            continue;
        }
        if wl.kind != "Deployment" && wl.kind != "StatefulSet" {
            continue;
        }

        // 1. Colocated replicas: >=2 running pods all on 1 single node
        if let Some(pod_nodes) = workload_pod_nodes.get(&(wl.namespace.clone(), wl.name.clone())) {
            let distinct_nodes: HashSet<&str> = pod_nodes.iter().map(String::as_str).collect();
            if pod_nodes.len() >= 2 && distinct_nodes.len() == 1 {
                let single_node = distinct_nodes.into_iter().next().unwrap_or("unknown");
                findings.push(HygieneFinding {
                    id: format!(
                        "hyg-{}",
                        &compute_fingerprint(&["ha-colocated", &wl.namespace, &wl.name])[..10]
                    ),
                    category: HygieneCategory::BestPractice,
                    severity: ErrorSeverity::Warning,
                    resource_kind: wl.kind.clone(),
                    namespace: Some(wl.namespace.clone()),
                    resource_name: wl.name.clone(),
                    issue: format!(
                        "HA risk: all {} running pods are colocated on single node '{}'",
                        pod_nodes.len(),
                        single_node
                    ),
                    recommendation:
                        "Add topologySpreadConstraints (kubernetes.io/hostname) or podAntiAffinity to spread replicas across worker nodes"
                            .to_string(),
                    suggested_command: Some(format!(
                        "kubectl get pods -n {} -o wide | grep {}",
                        wl.namespace, wl.name
                    )),
                });
            }
        }

        // 2. SPOF: critical ingress/DNS controller or ingress-namespace workload with desired == 1
        let is_critical_spof = wl.name.contains("traefik")
            || wl.name.contains("coredns")
            || wl.name.contains("ingress")
            || (!is_system_ns(&wl.namespace) && ingress_namespaces.contains(wl.namespace.as_str()));
        if is_critical_spof && wl.desired == 1 {
            findings.push(HygieneFinding {
                id: format!(
                    "hyg-{}",
                    &compute_fingerprint(&["ha-spof", &wl.namespace, &wl.name])[..10]
                ),
                category: HygieneCategory::BestPractice,
                severity: ErrorSeverity::Warning,
                resource_kind: wl.kind.clone(),
                namespace: Some(wl.namespace.clone()),
                resource_name: wl.name.clone(),
                issue: "Single replica (SPOF) on multi-node cluster".to_string(),
                recommendation:
                    "Scale to >= 2 replicas with hostname topology spread for worker-node failover"
                        .to_string(),
                suggested_command: Some(format!(
                    "kubectl scale {} {} -n {} --replicas=2",
                    wl.kind.to_lowercase(),
                    wl.name,
                    wl.namespace
                )),
            });
        }
    }

    // 3. Node Memory Imbalance detection (>= 25% spread between highest & lowest node)
    let mut mem_pcts: Vec<(&str, f64)> = Vec::new();
    for n in &ready_nodes {
        if let (Some(used_s), Some(alloc_s)) = (n.memory_usage.as_deref(), Some(n.memory_allocatable.as_str())) {
            if let (Some(used), Some(alloc)) = (parse_mem_bytes_hygiene(used_s), parse_mem_bytes_hygiene(alloc_s)) {
                if alloc > 0 {
                    mem_pcts.push((n.name.as_str(), (used as f64 / alloc as f64) * 100.0));
                }
            }
        }
    }
    if mem_pcts.len() >= 2 {
        mem_pcts.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        let (min_node, min_pct) = mem_pcts[0];
        let (max_node, max_pct) = mem_pcts[mem_pcts.len() - 1];
        if max_pct - min_pct >= 25.0 {
            findings.push(HygieneFinding {
                id: format!("hyg-{}", &compute_fingerprint(&["node-imbalance", max_node])[..10]),
                category: HygieneCategory::BestPractice,
                severity: ErrorSeverity::Warning,
                resource_kind: "Node".to_string(),
                namespace: None,
                resource_name: max_node.to_string(),
                issue: format!(
                    "Node memory imbalance: {} at {:.0}% vs {} at {:.0}%",
                    max_node, max_pct, min_node, min_pct
                ),
                recommendation:
                    "Rebalance workloads (rollout restart or add topologySpreadConstraints) to distribute memory across workers"
                        .to_string(),
                suggested_command: Some("kubectl top nodes && kubectl get pods -A -o wide".to_string()),
            });
        }
    }

    findings
}

fn parse_mem_bytes_hygiene(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if let Some(v) = s.strip_suffix("Ki") {
        v.parse::<u64>().ok().map(|n| n.saturating_mul(1024))
    } else if let Some(v) = s.strip_suffix("Mi") {
        v.parse::<u64>().ok().map(|n| n.saturating_mul(1024 * 1024))
    } else if let Some(v) = s.strip_suffix("Gi") {
        v.parse::<u64>()
            .ok()
            .map(|n| n.saturating_mul(1024 * 1024 * 1024))
    } else {
        s.parse::<u64>().ok()
    }
}

/// Compute an overall 0..=100 cluster health score from active (non-silenced) incidents, node readiness, and hygiene.
pub fn compute_health_score(snapshot: &MonitorSnapshot) -> i32 {
    let mut score: i32 = 100;
    for inc in &snapshot.incidents {
        if inc.silenced {
            continue;
        }
        match inc.severity {
            ErrorSeverity::Critical => score -= 12,
            ErrorSeverity::Warning => score -= 5,
        }
    }
    let not_ready_nodes = snapshot.nodes.iter().filter(|n| !n.ready).count() as i32;
    score -= not_ready_nodes * 10;

    let hygiene_penalty = (snapshot.hygiene.len() as i32).min(20);
    score -= hygiene_penalty;

    score.clamp(0, 100)
}
