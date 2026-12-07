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

/// Compute an overall 0..=100 cluster health score from incidents, node readiness, and hygiene.
pub fn compute_health_score(snapshot: &MonitorSnapshot) -> i32 {
    let mut score: i32 = 100;
    for inc in &snapshot.incidents {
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
