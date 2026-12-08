use std::collections::HashMap;

use chrono::Utc;
use k8s_openapi::api::core::v1::{ContainerState, ContainerStatus, Pod};
use kube::ResourceExt;

use crate::{
    collectors::{
        events::{lookup_events, EventKey},
        logs::{ContainerLogTarget, LogFetchTask},
        namespace_selected,
    },
    crd::{
        ErrorComponent, ErrorEvent, ErrorSeverity, EvidenceRef, ResourceHealthCount, ResourceRef,
    },
    models::{compute_fingerprint, make_error_id, ErrorRecord, PodSummary},
};

const CONTROL_PLANE_PREFIXES: &[&str] = &[
    "kube-apiserver",
    "etcd",
    "kube-scheduler",
    "kube-controller-manager",
    "coredns",
    "kube-proxy",
];

pub fn is_control_plane_pod(pod: &Pod) -> bool {
    if pod.namespace().as_deref() != Some("kube-system") {
        return false;
    }
    let name = pod.name_any();
    if CONTROL_PLANE_PREFIXES.iter().any(|p| name.starts_with(p)) {
        return true;
    }
    if let Some(labels) = pod.metadata.labels.as_ref() {
        if let Some(comp) = labels.get("component") {
            if CONTROL_PLANE_PREFIXES.iter().any(|p| p == comp) {
                return true;
            }
        }
        if let Some(app) = labels.get("k8s-app") {
            if CONTROL_PLANE_PREFIXES.iter().any(|p| app.contains(p)) {
                return true;
            }
        }
    }
    false
}

fn inspect_container_state(state: Option<&ContainerState>) -> Option<(ErrorSeverity, String)> {
    let st = state?;
    if let Some(waiting) = st.waiting.as_ref() {
        let reason = waiting.reason.as_deref().unwrap_or("");
        match reason {
            "CrashLoopBackOff"
            | "ImagePullBackOff"
            | "ErrImagePull"
            | "CreateContainerConfigError"
            | "CreateContainerError"
            | "InvalidImageName" => {
                let suffix = waiting
                    .message
                    .as_deref()
                    .map(|m| format!(": {m}"))
                    .unwrap_or_default();
                return Some((ErrorSeverity::Critical, format!("{reason}{suffix}")));
            }
            _ => {}
        }
    }
    if let Some(terminated) = st.terminated.as_ref() {
        let reason = terminated.reason.as_deref().unwrap_or("");
        if reason == "OOMKilled" || terminated.exit_code == 137 {
            return Some((
                ErrorSeverity::Critical,
                format!("OOMKilled (Exit Code {})", terminated.exit_code),
            ));
        }
        if terminated.exit_code != 0 {
            return Some((
                ErrorSeverity::Warning,
                format!(
                    "Container terminated with exit code {} ({reason})",
                    terminated.exit_code
                ),
            ));
        }
    }
    None
}

fn container_has_previous(cs: &ContainerStatus) -> bool {
    cs.restart_count > 0
        || cs
            .last_state
            .as_ref()
            .and_then(|s| s.terminated.as_ref())
            .is_some()
}

/// Inspect a Pod's status, initContainers, containers, and events to extract an active issue.
/// Returns `(severity, symptom, first_faulty_container, any_restarts)`.
pub fn inspect_pod_issue(
    pod: &Pod,
    pod_events: &[ErrorEvent],
) -> Option<(ErrorSeverity, String, Option<String>, bool)> {
    let status = pod.status.as_ref()?;
    let phase = status.phase.as_deref().unwrap_or("Unknown");
    let reason = status.reason.as_deref().unwrap_or("");

    if reason == "Evicted" {
        let msg = status.message.as_deref().unwrap_or("Pod was evicted");
        return Some((
            ErrorSeverity::Critical,
            format!("Evicted: {msg}"),
            None,
            false,
        ));
    }

    let init_statuses = status.init_container_statuses.as_deref().unwrap_or(&[]);
    let container_statuses = status.container_statuses.as_deref().unwrap_or(&[]);

    let mut max_sev: Option<ErrorSeverity> = None;
    let mut symptoms: Vec<String> = Vec::new();
    let mut first_container: Option<String> = None;
    let mut any_restarts = false;

    for (is_init, cs) in init_statuses
        .iter()
        .map(|c| (true, c))
        .chain(container_statuses.iter().map(|c| (false, c)))
    {
        let found = inspect_container_state(cs.state.as_ref()).or_else(|| {
            if cs.restart_count > 0 && !cs.ready {
                inspect_container_state(cs.last_state.as_ref())
            } else {
                None
            }
        });

        if let Some((sev, msg)) = found {
            if max_sev != Some(ErrorSeverity::Critical) {
                max_sev = Some(sev);
            }
            if first_container.is_none() {
                first_container = Some(cs.name.clone());
            }
            if container_has_previous(cs) {
                any_restarts = true;
            }
            let prefix = if is_init {
                format!("init/{}", cs.name)
            } else {
                cs.name.clone()
            };
            symptoms.push(format!("{prefix}: {msg}"));
        }
    }

    if let Some(sev) = max_sev {
        return Some((sev, symptoms.join("; "), first_container, any_restarts));
    }

    if phase == "Pending" {
        let is_creating = init_statuses
            .iter()
            .chain(container_statuses.iter())
            .any(|cs| {
                matches!(
                    cs.state
                        .as_ref()
                        .and_then(|s| s.waiting.as_ref())
                        .and_then(|w| w.reason.as_deref()),
                    Some("ContainerCreating" | "PodInitializing")
                )
            });
        let has_warning_event = pod_events
            .iter()
            .any(|e| e.event_type.as_deref() == Some("Warning"));
        let within_grace_period = pod
            .metadata
            .creation_timestamp
            .as_ref()
            .map(|ts| (Utc::now() - ts.0).num_seconds() < 45)
            .unwrap_or(false);

        if is_creating && !has_warning_event && within_grace_period {
            return None;
        }

        let sched_reason = pod_events
            .iter()
            .find(|e| e.reason == "FailedScheduling" || e.reason == "FailedAttachVolume")
            .map(|e| format!("Pending ({})", e.message))
            .unwrap_or_else(|| "Pod stuck in Pending".to_string());
        return Some((ErrorSeverity::Warning, sched_reason, None, false));
    }

    if phase == "Failed" {
        let fail_detail = match (
            status.reason.as_deref().filter(|s| !s.is_empty()),
            status.message.as_deref().filter(|s| !s.is_empty()),
        ) {
            (Some(r), Some(m)) => format!("Pod Failed ({r}): {m}"),
            (Some(r), None) => format!("Pod Failed ({r})"),
            (None, Some(m)) => format!("Pod Failed: {m}"),
            (None, None) => "Pod is in Failed phase".to_string(),
        };
        return Some((ErrorSeverity::Critical, fail_detail, None, false));
    }

    let total_containers = container_statuses.len();
    let ready_containers = container_statuses.iter().filter(|c| c.ready).count();
    let restarts: i32 = container_statuses.iter().map(|c| c.restart_count).sum();
    let all_ready = total_containers > 0 && ready_containers == total_containers;

    if phase == "Running" && !all_ready {
        if let Some(unhealthy_ev) = pod_events
            .iter()
            .find(|e| e.reason == "Unhealthy" && e.event_type.as_deref() == Some("Warning"))
        {
            return Some((
                ErrorSeverity::Warning,
                format!("Probe Unhealthy: {}", unhealthy_ev.message),
                None,
                restarts > 0,
            ));
        }
        let past_grace_period = pod
            .metadata
            .creation_timestamp
            .as_ref()
            .map(|ts| (Utc::now() - ts.0).num_seconds() >= 45)
            .unwrap_or(false);
        if past_grace_period {
            let first_unready = container_statuses
                .iter()
                .find(|c| !c.ready)
                .map(|c| c.name.clone());
            return Some((
                ErrorSeverity::Warning,
                format!("Containers not ready ({ready_containers}/{total_containers})"),
                first_unready,
                restarts > 0,
            ));
        }
    }

    None
}

/// Extract metadata-only references (PVCs, ConfigMaps, Secrets) from a Pod spec.
/// Never reads Secret data/values.
fn extract_pod_refs(pod: &Pod) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut pvcs = Vec::new();
    let mut config_maps = Vec::new();
    let mut secrets = Vec::new();

    if let Some(spec) = pod.spec.as_ref() {
        if let Some(volumes) = spec.volumes.as_ref() {
            for vol in volumes {
                if let Some(pvc) = vol.persistent_volume_claim.as_ref() {
                    if !pvcs.contains(&pvc.claim_name) {
                        pvcs.push(pvc.claim_name.clone());
                    }
                }
                if let Some(cm) = vol.config_map.as_ref() {
                    if !config_maps.contains(&cm.name) {
                        config_maps.push(cm.name.clone());
                    }
                }
                if let Some(sec) = vol.secret.as_ref() {
                    if let Some(name) = sec.secret_name.as_ref() {
                        if !secrets.contains(name) {
                            secrets.push(name.clone());
                        }
                    }
                }
            }
        }
        for c in spec
            .containers
            .iter()
            .chain(spec.init_containers.iter().flatten())
        {
            if let Some(env_from) = c.env_from.as_ref() {
                for ef in env_from {
                    if let Some(cm) = ef.config_map_ref.as_ref() {
                        if !config_maps.contains(&cm.name) {
                            config_maps.push(cm.name.clone());
                        }
                    }
                    if let Some(sec) = ef.secret_ref.as_ref() {
                        if !secrets.contains(&sec.name) {
                            secrets.push(sec.name.clone());
                        }
                    }
                }
            }
            if let Some(envs) = c.env.as_ref() {
                for env in envs {
                    if let Some(vf) = env.value_from.as_ref() {
                        if let Some(cm) = vf.config_map_key_ref.as_ref() {
                            if !config_maps.contains(&cm.name) {
                                config_maps.push(cm.name.clone());
                            }
                        }
                        if let Some(sec) = vf.secret_key_ref.as_ref() {
                            if !secrets.contains(&sec.name) {
                                secrets.push(sec.name.clone());
                            }
                        }
                    }
                }
            }
        }
    }

    (pvcs, config_maps, secrets)
}

fn should_skip_waiting_log_fetch(cs: &ContainerStatus) -> bool {
    if cs.restart_count > 0
        || cs
            .last_state
            .as_ref()
            .and_then(|s| s.terminated.as_ref())
            .is_some()
    {
        return false;
    }
    matches!(
        cs.state
            .as_ref()
            .and_then(|s| s.waiting.as_ref())
            .and_then(|w| w.reason.as_deref()),
        Some(
            "ImagePullBackOff"
                | "ErrImagePull"
                | "InvalidImageName"
                | "CreateContainerConfigError"
                | "CreateContainerError"
                | "ContainerCreating"
                | "PodInitializing"
        )
    )
}

fn build_all_container_log_targets(pod: &Pod, has_issue: bool) -> Vec<ContainerLogTarget> {
    let status = pod.status.as_ref();
    let init_statuses = status
        .and_then(|s| s.init_container_statuses.as_deref())
        .unwrap_or(&[]);
    let container_statuses = status
        .and_then(|s| s.container_statuses.as_deref())
        .unwrap_or(&[]);

    let mut targets = Vec::new();

    for cs in init_statuses {
        if should_skip_waiting_log_fetch(cs) {
            continue;
        }
        let succeeded_cleanly = !has_issue
            && cs.restart_count == 0
            && cs
                .last_state
                .as_ref()
                .and_then(|s| s.terminated.as_ref())
                .is_none()
            && cs
                .state
                .as_ref()
                .and_then(|s| s.terminated.as_ref())
                .map(|t| t.exit_code == 0)
                .unwrap_or(false);
        if succeeded_cleanly {
            continue;
        }
        targets.push(ContainerLogTarget {
            container_name: cs.name.clone(),
            is_init: true,
            has_restarts: container_has_previous(cs),
        });
    }
    for cs in container_statuses {
        if should_skip_waiting_log_fetch(cs) {
            continue;
        }
        targets.push(ContainerLogTarget {
            container_name: cs.name.clone(),
            is_init: false,
            has_restarts: container_has_previous(cs),
        });
    }

    if init_statuses.is_empty()
        && container_statuses.is_empty()
        && pod
            .spec
            .as_ref()
            .and_then(|s| s.node_name.as_ref())
            .is_some()
    {
        if let Some(spec) = pod.spec.as_ref() {
            for c in spec.init_containers.iter().flatten() {
                targets.push(ContainerLogTarget {
                    container_name: c.name.clone(),
                    is_init: true,
                    has_restarts: false,
                });
            }
            for c in &spec.containers {
                targets.push(ContainerLogTarget {
                    container_name: c.name.clone(),
                    is_init: false,
                    has_restarts: false,
                });
            }
        }
    }

    targets
}

pub fn collect_pods(
    all_pods: &[Pod],
    namespaces: &[String],
    scan_logs: bool,
    event_index: &HashMap<EventKey, Vec<ErrorEvent>>,
    now: &str,
    errors: &mut Vec<ErrorRecord>,
) -> (Vec<PodSummary>, ResourceHealthCount, Vec<LogFetchTask>) {
    let mut pod_summaries = Vec::new();
    let mut pods_health = ResourceHealthCount::default();
    let mut log_tasks = Vec::new();

    for pod in all_pods {
        let ns = pod.namespace().unwrap_or_else(|| "default".to_string());
        let control_plane = is_control_plane_pod(pod);
        if !control_plane && !namespace_selected(&ns, namespaces) {
            continue;
        }

        let name = pod.name_any();
        let status = pod.status.as_ref();
        let phase = status
            .and_then(|s| s.phase.clone())
            .unwrap_or_else(|| "Unknown".to_string());
        let container_statuses = status
            .and_then(|s| s.container_statuses.as_deref())
            .unwrap_or(&[]);

        let spec_containers = pod.spec.as_ref().map(|s| s.containers.len()).unwrap_or(0);
        let total_containers = if spec_containers > 0 {
            spec_containers
        } else {
            container_statuses.len()
        };
        let ready_containers = container_statuses.iter().filter(|c| c.ready).count();
        let restarts: i32 = container_statuses.iter().map(|c| c.restart_count).sum();
        let container_names: Vec<String> = pod
            .spec
            .as_ref()
            .map(|s| s.containers.iter().map(|c| c.name.clone()).collect())
            .unwrap_or_default();
        let init_container_names: Vec<String> = pod
            .spec
            .as_ref()
            .and_then(|s| s.init_containers.as_ref())
            .map(|v| v.iter().map(|c| c.name.clone()).collect())
            .unwrap_or_default();

        let owner = pod.metadata.owner_references.as_ref().and_then(|refs| {
            refs.iter()
                .find(|r| r.controller == Some(true))
                .or_else(|| refs.first())
        });
        let owner_kind = owner.map(|r| r.kind.clone());
        let owner_name = owner.map(|r| r.name.clone());
        let (pvc_refs, config_map_refs, secret_refs) = extract_pod_refs(pod);

        let pod_events = lookup_events(event_index, "Pod", Some(&ns), &name);
        let issue = inspect_pod_issue(pod, &pod_events);

        let all_ready = total_containers == 0 || ready_containers == total_containers;
        let healthy =
            issue.is_none() && (phase == "Succeeded" || (phase == "Running" && all_ready));
        if healthy {
            pods_health.healthy += 1;
        } else {
            pods_health.unhealthy += 1;
        }

        let issue_text = issue.as_ref().map(|(_, s, _, _)| s.clone());
        let targets = build_all_container_log_targets(pod, issue.is_some());

        if let Some((sev, symptom, _, has_restarts)) = issue {
            let component = if control_plane {
                ErrorComponent::ControlPlane
            } else {
                ErrorComponent::Pod
            };

            let mut cmds = vec![
                format!("kubectl describe pod {name} -n {ns}"),
                format!("kubectl logs {name} -n {ns} --all-containers --tail=100"),
            ];
            if has_restarts {
                cmds.push(format!(
                    "kubectl logs {name} -n {ns} --all-containers --previous --tail=100"
                ));
            }

            let mut related = Vec::new();
            if let Some(node_name) = pod.spec.as_ref().and_then(|s| s.node_name.as_ref()) {
                related.push(ResourceRef {
                    kind: "Node".to_string(),
                    namespace: None,
                    name: node_name.clone(),
                    role: Some("scheduled-on".to_string()),
                });
            }
            for pvc in &pvc_refs {
                related.push(ResourceRef {
                    kind: "PersistentVolumeClaim".to_string(),
                    namespace: Some(ns.clone()),
                    name: pvc.clone(),
                    role: Some("mounts".to_string()),
                });
            }

            let error_index = errors.len();
            errors.push(ErrorRecord {
                id: make_error_id("pod", Some(&ns), &name, "status"),
                severity: sev,
                component,
                namespace: Some(ns.clone()),
                resource_kind: "Pod".to_string(),
                resource_name: name.clone(),
                timestamp: now.to_string(),
                symptom: symptom.clone(),
                events: pod_events,
                log_snippet: None,
                suggested_commands: cmds,
                fingerprint: Some(compute_fingerprint(&["Pod", &ns, &name, "status"])),
                first_seen: None,
                last_seen: None,
                occurrences: None,
                resolved_at: None,
                status: None,
                confidence: Some(90),
                impact: Some("Workload pod is not healthy or cannot serve traffic".to_string()),
                evidence_refs: vec![EvidenceRef {
                    kind: "PodStatus".to_string(),
                    summary: symptom,
                    timestamp: Some(now.to_string()),
                }],
                related_resources: related,
                recommended_actions: vec![format!(
                    "Inspect pod events and container logs for {ns}/{name}"
                )],
                runbook_url: None,
            });

            if !targets.is_empty() {
                log_tasks.push(LogFetchTask {
                    error_index: Some(error_index),
                    namespace: ns.clone(),
                    pod_name: name.clone(),
                    containers: targets,
                    is_control_plane: control_plane,
                    pod_events: Vec::new(),
                });
            }
        } else if phase == "Running" && scan_logs && !targets.is_empty() {
            log_tasks.push(LogFetchTask {
                error_index: None,
                namespace: ns.clone(),
                pod_name: name.clone(),
                containers: targets,
                is_control_plane: control_plane,
                pod_events,
            });
        }

        pod_summaries.push(PodSummary {
            namespace: ns,
            name,
            phase,
            ready: format!("{ready_containers}/{total_containers}"),
            restarts,
            node_name: pod.spec.as_ref().and_then(|s| s.node_name.clone()),
            issue: issue_text,
            containers: container_names,
            init_containers: init_container_names,
            owner_kind,
            owner_name,
            pvc_refs,
            config_map_refs,
            secret_refs,
            cpu_usage: None,
            memory_usage: None,
        });
    }

    (pod_summaries, pods_health, log_tasks)
}

fn parse_cpu_nanocores(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if let Some(v) = s.strip_suffix('n') {
        v.parse::<u64>().ok()
    } else if let Some(v) = s.strip_suffix('u') {
        v.parse::<u64>().ok().map(|n| n.saturating_mul(1_000))
    } else if let Some(v) = s.strip_suffix('m') {
        v.parse::<u64>().ok().map(|n| n.saturating_mul(1_000_000))
    } else {
        s.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| (v * 1_000_000_000.0) as u64)
    }
}

fn parse_memory_bytes(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if let Some(v) = s.strip_suffix("Ki") {
        v.parse::<u64>().ok().map(|n| n.saturating_mul(1024))
    } else if let Some(v) = s.strip_suffix("Mi") {
        v.parse::<u64>()
            .ok()
            .map(|n| n.saturating_mul(1024 * 1024))
    } else if let Some(v) = s.strip_suffix("Gi") {
        v.parse::<u64>()
            .ok()
            .map(|n| n.saturating_mul(1024 * 1024 * 1024))
    } else if let Some(v) = s.strip_suffix('K').or_else(|| s.strip_suffix('k')) {
        v.parse::<u64>().ok().map(|n| n.saturating_mul(1_000))
    } else if let Some(v) = s.strip_suffix('M') {
        v.parse::<u64>().ok().map(|n| n.saturating_mul(1_000_000))
    } else if let Some(v) = s.strip_suffix('G') {
        v.parse::<u64>()
            .ok()
            .map(|n| n.saturating_mul(1_000_000_000))
    } else {
        s.parse::<u64>().ok()
    }
}

fn format_cpu_millicores(nanocores: u64) -> String {
    let millis = (nanocores + 500_000) / 1_000_000;
    format!("{millis}m")
}

fn format_memory_short(bytes: u64) -> String {
    const GIB: u64 = 1024 * 1024 * 1024;
    const MIB: u64 = 1024 * 1024;
    if bytes >= GIB {
        format!("{:.1}Gi", bytes as f64 / GIB as f64)
    } else if bytes >= MIB {
        format!("{}Mi", (bytes + MIB / 2) / MIB)
    } else {
        format!("{}Ki", bytes / 1024)
    }
}

/// Optional pod CPU/memory metrics fetched from `metrics.k8s.io/v1beta1` (`PodMetrics`).
/// Sums container usage per pod and returns `(namespace, pod_name) -> (cpu_usage, memory_usage)`.
pub async fn fetch_pod_metrics(
    client: &kube::Client,
    metrics: &crate::metrics::MetricsRegistry,
) -> HashMap<(String, String), (Option<String>, Option<String>)> {
    use std::sync::atomic::Ordering;
    use kube::{
        api::{DynamicObject, ListParams},
        core::GroupVersionKind,
        discovery::ApiResource,
        Api,
    };

    let mut map = HashMap::new();
    let gvk = GroupVersionKind::gvk("metrics.k8s.io", "v1beta1", "PodMetrics");
    let ar = ApiResource::from_gvk(&gvk);
    let api: Api<DynamicObject> = Api::all_with(client.clone(), &ar);
    let lp = ListParams::default();

    metrics
        .k8s_api_requests_total
        .fetch_add(1, Ordering::Relaxed);
    match crate::k8s::retry_k8s(
        "list_pod_metrics",
        crate::k8s::DEFAULT_K8S_REQUEST_TIMEOUT,
        0,
        || api.list(&lp),
    )
    .await
    {
        Ok(list) => {
            for item in list.items {
                let ns = item.namespace().unwrap_or_else(|| "default".to_string());
                let name = item.name_any();
                let mut total_cpu_nano: u64 = 0;
                let mut total_mem_bytes: u64 = 0;
                let mut has_cpu = false;
                let mut has_mem = false;

                if let Some(containers) = item
                    .data
                    .get("containers")
                    .and_then(|v| v.as_array())
                {
                    for c in containers {
                        if let Some(cpu_str) = c.pointer("/usage/cpu").and_then(|v| v.as_str()) {
                            if let Some(n) = parse_cpu_nanocores(cpu_str) {
                                total_cpu_nano = total_cpu_nano.saturating_add(n);
                                has_cpu = true;
                            }
                        }
                        if let Some(mem_str) = c.pointer("/usage/memory").and_then(|v| v.as_str()) {
                            if let Some(b) = parse_memory_bytes(mem_str) {
                                total_mem_bytes = total_mem_bytes.saturating_add(b);
                                has_mem = true;
                            }
                        }
                    }
                }

                map.insert(
                    (ns, name),
                    (
                        has_cpu.then(|| format_cpu_millicores(total_cpu_nano)),
                        has_mem.then(|| format_memory_short(total_mem_bytes)),
                    ),
                );
            }
        }
        Err(err) => {
            tracing::debug!(error = %err, "metrics.k8s.io PodMetrics unavailable; skipping pod usage metrics");
        }
    }
    map
}
