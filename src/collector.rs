use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::Utc;
use futures::stream::{self, StreamExt};
use k8s_openapi::api::{
    apps::v1::{DaemonSet, Deployment, StatefulSet},
    batch::v1::Job,
    core::v1::{
        ContainerState, Endpoints, Event, Node, PersistentVolumeClaim, Pod, Service,
    },
    networking::v1::Ingress,
};
use kube::{
    api::{DynamicObject, ListParams, LogParams},
    core::GroupVersionKind,
    discovery::ApiResource,
    Api, Client, ResourceExt,
};
use regex::Regex;
use tracing::{debug, warn};

use crate::{
    crd::{
        ErrorComponent, ErrorEvent, ErrorSeverity, ErrorSummaryCount, LogConfig,
        ResourceHealthCount, SystemMonitorSpec, SystemMonitorStatus,
    },
    models::{
        make_error_id, ErrorRecord, IngressSummary, MonitorSnapshot, NodeSummary, PodSummary,
        PvcSummary, ServiceSummary, WorkloadSummary,
    },
};

const CONTROL_PLANE_PREFIXES: &[&str] = &[
    "kube-apiserver",
    "etcd",
    "kube-scheduler",
    "kube-controller-manager",
    "coredns",
    "kube-proxy",
];

type EventKey = (String, String, String); // (kind, namespace, name)

/// Compile regex patterns from `LogConfig`, skipping invalid patterns with a warning.
pub fn compile_log_patterns(patterns: &[String]) -> Vec<Regex> {
    patterns
        .iter()
        .filter_map(|pat| match Regex::new(pat) {
            Ok(re) => Some(re),
            Err(err) => {
                warn!(pattern = %pat, error = %err, "Ignoring invalid log regex pattern");
                None
            }
        })
        .collect()
}

/// Filter log text to lines matching any configured regex, keeping up to `max_lines`.
pub fn extract_matching_log_lines(raw_logs: &str, patterns: &[Regex], max_lines: usize) -> Option<String> {
    if patterns.is_empty() || raw_logs.trim().is_empty() {
        return None;
    }

    let matched: Vec<&str> = raw_logs
        .lines()
        .filter(|line| patterns.iter().any(|re| re.is_match(line)))
        .collect();

    if matched.is_empty() {
        return None;
    }

    let start = matched.len().saturating_sub(max_lines);
    Some(matched[start..].join("\n"))
}

fn namespace_selected(ns: &str, configured: &[String]) -> bool {
    if configured.is_empty() || configured.iter().any(|item| item == "*") {
        return true;
    }
    configured.iter().any(|item| item == ns)
}

fn build_event_index(events: &[Event]) -> HashMap<EventKey, Vec<ErrorEvent>> {
    let mut index: HashMap<EventKey, Vec<ErrorEvent>> = HashMap::new();
    for ev in events {
        let kind = ev.involved_object.kind.clone().unwrap_or_default();
        let ns = ev.involved_object.namespace.clone().unwrap_or_default();
        let name = ev.involved_object.name.clone().unwrap_or_default();
        if kind.is_empty() || name.is_empty() {
            continue;
        }
        let item = ErrorEvent {
            event_type: ev.type_.clone(),
            reason: ev.reason.clone().unwrap_or_else(|| "Unknown".to_string()),
            message: ev.message.clone().unwrap_or_default(),
            count: ev.count,
            last_seen: ev
                .last_timestamp
                .as_ref()
                .map(|t| t.0.to_rfc3339())
                .or_else(|| ev.event_time.as_ref().map(|t| t.0.to_rfc3339())),
        };
        index.entry((kind, ns, name)).or_default().push(item);
    }

    for list in index.values_mut() {
        list.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
        list.truncate(5);
    }
    index
}

fn lookup_events(
    index: &HashMap<EventKey, Vec<ErrorEvent>>,
    kind: &str,
    ns: Option<&str>,
    name: &str,
) -> Vec<ErrorEvent> {
    index
        .get(&(
            kind.to_string(),
            ns.unwrap_or_default().to_string(),
            name.to_string(),
        ))
        .cloned()
        .unwrap_or_default()
}

/// Optional node CPU/memory metrics fetched from `metrics.k8s.io/v1beta1`.
async fn fetch_node_metrics(client: &Client) -> HashMap<String, (Option<String>, Option<String>)> {
    let mut map = HashMap::new();
    let gvk = GroupVersionKind::gvk("metrics.k8s.io", "v1beta1", "NodeMetrics");
    let ar = ApiResource::from_gvk(&gvk);
    let api: Api<DynamicObject> = Api::all_with(client.clone(), &ar);

    match api.list(&ListParams::default()).await {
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
        }
        Err(err) => {
            debug!(error = %err, "metrics.k8s.io not available; skipping node usage metrics");
        }
    }
    map
}

fn is_control_plane_pod(pod: &Pod) -> bool {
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
            "CrashLoopBackOff" => {
                return Some((
                    ErrorSeverity::Critical,
                    format!(
                        "CrashLoopBackOff{}",
                        waiting
                            .message
                            .as_deref()
                            .map(|m| format!(": {m}"))
                            .unwrap_or_default()
                    ),
                ));
            }
            "ImagePullBackOff" | "ErrImagePull" => {
                return Some((
                    ErrorSeverity::Critical,
                    format!(
                        "{reason}{}",
                        waiting
                            .message
                            .as_deref()
                            .map(|m| format!(": {m}"))
                            .unwrap_or_default()
                    ),
                ));
            }
            "CreateContainerConfigError" | "CreateContainerError" => {
                return Some((
                    ErrorSeverity::Critical,
                    format!(
                        "{reason}{}",
                        waiting
                            .message
                            .as_deref()
                            .map(|m| format!(": {m}"))
                            .unwrap_or_default()
                    ),
                ));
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
                format!("Container terminated with exit code {} ({reason})", terminated.exit_code),
            ));
        }
    }
    None
}

async fn fetch_pod_log_snippet(
    client: &Client,
    namespace: &str,
    pod_name: &str,
    container: Option<&str>,
    log_config: &LogConfig,
    patterns: &[Regex],
    prefer_previous: bool,
) -> Option<String> {
    let pods_api: Api<Pod> = Api::namespaced(client.clone(), namespace);
    let tail = Some(log_config.tail_lines.max(1));

    if prefer_previous && log_config.fetch_previous_logs {
        let prev_params = LogParams {
            container: container.map(|s| s.to_string()),
            previous: true,
            tail_lines: tail,
            ..Default::default()
        };
        if let Ok(prev_logs) = pods_api.logs(pod_name, &prev_params).await {
            if let Some(snippet) = extract_matching_log_lines(&prev_logs, patterns, 15) {
                return Some(format!("[--previous]\n{snippet}"));
            }
            let tail_prev: Vec<&str> = prev_logs.lines().rev().take(12).collect();
            if !tail_prev.is_empty() {
                let ordered: Vec<&str> = tail_prev.into_iter().rev().collect();
                return Some(format!("[--previous]\n{}", ordered.join("\n")));
            }
        }
    }

    let curr_params = LogParams {
        container: container.map(|s| s.to_string()),
        previous: false,
        tail_lines: tail,
        ..Default::default()
    };
    if let Ok(curr_logs) = pods_api.logs(pod_name, &curr_params).await {
        if let Some(snippet) = extract_matching_log_lines(&curr_logs, patterns, 15) {
            return Some(snippet);
        }
    }

    None
}

pub struct CollectionOutcome {
    pub snapshot: MonitorSnapshot,
    pub failed_kinds: HashSet<String>,
}

/// Inspect a Pod's status, initContainers, containers, and events to extract an active issue.
pub fn inspect_pod_issue(
    pod: &Pod,
    pod_events: &[ErrorEvent],
) -> Option<(ErrorSeverity, String, Option<String>, bool)> {
    let status = pod.status.as_ref()?;
    let phase = status.phase.as_deref().unwrap_or("Unknown");
    let reason = status.reason.as_deref().unwrap_or("");

    if reason == "Evicted" {
        let msg = status
            .message
            .as_deref()
            .unwrap_or("Pod was evicted");
        return Some((ErrorSeverity::Critical, format!("Evicted: {msg}"), None, false));
    }

    let init_statuses = status
        .init_container_statuses
        .as_deref()
        .unwrap_or(&[]);
    let container_statuses = status
        .container_statuses
        .as_deref()
        .unwrap_or(&[]);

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
            if first_container.is_none() && !is_init {
                first_container = Some(cs.name.clone());
            } else if first_container.is_none() && is_init {
                first_container = Some(cs.name.clone());
            }
            if cs.restart_count > 0 {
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
            .find(|e| e.reason == "FailedScheduling")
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
    }

    None
}

async fn fetch_list<K>(client: &Client) -> Result<Vec<K>, kube::Error>
where
    K: kube::Resource<DynamicType = ()>
        + Clone
        + std::fmt::Debug
        + serde::de::DeserializeOwned,
{
    let api: Api<K> = Api::all(client.clone());
    api.list(&ListParams::default()).await.map(|l| l.items)
}

struct LogFetchTask {
    error_index: Option<usize>,
    namespace: String,
    pod_name: String,
    container: Option<String>,
    prefer_previous: bool,
    is_control_plane: bool,
    pod_events: Vec<ErrorEvent>,
}

/// Collect cluster health and active errors across Control Plane, Nodes, Workloads/Pods,
/// Network, Storage, Events, and App Logs.
pub async fn collect_snapshot(client: &Client, spec: &SystemMonitorSpec) -> MonitorSnapshot {
    collect_snapshot_with_status(client, spec).await.snapshot
}

/// Collect cluster health and active errors, also reporting which resource kinds failed to list
/// so reconciliation can avoid deleting active CRs on partial API failures.
pub async fn collect_snapshot_with_status(
    client: &Client,
    spec: &SystemMonitorSpec,
) -> CollectionOutcome {
    let now = Utc::now().to_rfc3339();
    let patterns = compile_log_patterns(&spec.log_config.patterns);
    let mut failed_kinds: HashSet<String> = HashSet::new();

    let (
        events_res,
        node_metrics,
        nodes_res,
        pods_res,
        deployments_res,
        statefulsets_res,
        daemonsets_res,
        jobs_res,
        services_res,
        endpoints_res,
        ingresses_res,
        pvcs_res,
    ) = tokio::join!(
        fetch_list::<Event>(client),
        fetch_node_metrics(client),
        fetch_list::<Node>(client),
        fetch_list::<Pod>(client),
        fetch_list::<Deployment>(client),
        fetch_list::<StatefulSet>(client),
        fetch_list::<DaemonSet>(client),
        fetch_list::<Job>(client),
        fetch_list::<Service>(client),
        fetch_list::<Endpoints>(client),
        fetch_list::<Ingress>(client),
        fetch_list::<PersistentVolumeClaim>(client),
    );

    let events_list = match events_res {
        Ok(items) => items,
        Err(err) => {
            warn!(kind = "Event", error = %err, "Failed to list Kubernetes Events");
            Vec::new()
        }
    };
    let event_index = build_event_index(&events_list);

    let mut errors: Vec<ErrorRecord> = Vec::new();

    // 1. Nodes (+ optional metrics-server)
    let nodes = match nodes_res {
        Ok(items) => items,
        Err(err) => {
            warn!(kind = "Node", error = %err, "Failed to list Nodes; preserving existing Node CRs");
            failed_kinds.insert("Node".to_string());
            Vec::new()
        }
    };
    let mut node_summaries = Vec::with_capacity(nodes.len());
    let mut nodes_health = ResourceHealthCount::default();

    for node in &nodes {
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
                    "MemoryPressure" | "DiskPressure" | "PIDPressure"
                ) && c.status == "True"
                {
                    cond_labels.push(c.type_.clone());
                    pressure_issues.push(format!("{}: {}", c.type_, c.message.as_deref().unwrap_or("True")));
                }
            }
        }

        if ready && pressure_issues.is_empty() {
            nodes_health.healthy += 1;
        } else {
            nodes_health.unhealthy += 1;
        }

        if !ready {
            errors.push(ErrorRecord {
                id: make_error_id("node", None, &name, "not-ready"),
                severity: ErrorSeverity::Critical,
                component: ErrorComponent::Node,
                namespace: None,
                resource_kind: "Node".to_string(),
                resource_name: name.clone(),
                timestamp: now.clone(),
                symptom: "Node is NotReady".to_string(),
                events: lookup_events(&event_index, "Node", None, &name),
                log_snippet: None,
                suggested_commands: vec![
                    format!("kubectl describe node {name}"),
                    format!("kubectl get pods --all-namespaces --field-selector spec.nodeName={name}"),
                ],
            });
        }

        if !pressure_issues.is_empty() {
            errors.push(ErrorRecord {
                id: make_error_id("node", None, &name, "pressure"),
                severity: ErrorSeverity::Warning,
                component: ErrorComponent::Node,
                namespace: None,
                resource_kind: "Node".to_string(),
                resource_name: name.clone(),
                timestamp: now.clone(),
                symptom: pressure_issues.join("; "),
                events: lookup_events(&event_index, "Node", None, &name),
                log_snippet: None,
                suggested_commands: vec![
                    format!("kubectl describe node {name}"),
                    format!("kubectl top node {name}"),
                ],
            });
        }

        let cap = status.and_then(|s| s.capacity.as_ref());
        let alloc = status.and_then(|s| s.allocatable.as_ref());
        let (cpu_usage, memory_usage) = node_metrics.get(&name).cloned().unwrap_or((None, None));

        node_summaries.push(NodeSummary {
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
        });
    }

    // 2. Pods (Control Plane + Workloads/Pods + Logs)
    let all_pods = match pods_res {
        Ok(items) => items,
        Err(err) => {
            warn!(kind = "Pod", error = %err, "Failed to list Pods; preserving existing Pod CRs");
            failed_kinds.insert("Pod".to_string());
            Vec::new()
        }
    };

    let mut pod_summaries = Vec::new();
    let mut pods_health = ResourceHealthCount::default();
    let mut log_tasks: Vec<LogFetchTask> = Vec::new();

    for pod in &all_pods {
        let ns = pod.namespace().unwrap_or_else(|| "default".to_string());
        let control_plane = is_control_plane_pod(pod);
        if !control_plane && !namespace_selected(&ns, &spec.namespaces) {
            continue;
        }

        let name = pod.name_any();
        let status = pod.status.as_ref();
        let phase = status
            .and_then(|s| s.phase.clone())
            .unwrap_or_else(|| "Unknown".to_string());
        let container_statuses = status
            .and_then(|s| s.container_statuses.as_ref())
            .map(|v| v.as_slice())
            .unwrap_or(&[]);

        let total_containers = container_statuses.len();
        let ready_containers = container_statuses.iter().filter(|c| c.ready).count();
        let restarts: i32 = container_statuses.iter().map(|c| c.restart_count).sum();
        let container_names: Vec<String> = pod
            .spec
            .as_ref()
            .map(|s| s.containers.iter().map(|c| c.name.clone()).collect())
            .unwrap_or_default();

        let pod_events = lookup_events(&event_index, "Pod", Some(&ns), &name);
        let issue = inspect_pod_issue(pod, &pod_events);

        let healthy = issue.is_none() && (phase == "Running" || phase == "Succeeded");
        if healthy {
            pods_health.healthy += 1;
        } else {
            pods_health.unhealthy += 1;
        }

        let issue_text = issue.as_ref().map(|(_, s, _, _)| s.clone());

        if let Some((sev, symptom, container_name, has_restarts)) = issue {
            let component = if control_plane {
                ErrorComponent::ControlPlane
            } else {
                ErrorComponent::Pod
            };

            let mut cmds = vec![
                format!("kubectl describe pod {name} -n {ns}"),
                format!("kubectl logs {name} -n {ns} --tail=100"),
            ];
            if has_restarts {
                cmds.push(format!("kubectl logs {name} -n {ns} --previous --tail=100"));
            }

            let error_index = errors.len();
            errors.push(ErrorRecord {
                id: make_error_id("pod", Some(&ns), &name, "status"),
                severity: sev,
                component,
                namespace: Some(ns.clone()),
                resource_kind: "Pod".to_string(),
                resource_name: name.clone(),
                timestamp: now.clone(),
                symptom,
                events: pod_events,
                log_snippet: None,
                suggested_commands: cmds,
            });

            log_tasks.push(LogFetchTask {
                error_index: Some(error_index),
                namespace: ns.clone(),
                pod_name: name.clone(),
                container: container_name.or_else(|| container_names.first().cloned()),
                prefer_previous: has_restarts,
                is_control_plane: control_plane,
                pod_events: Vec::new(),
            });
        } else if phase == "Running" && !patterns.is_empty() {
            log_tasks.push(LogFetchTask {
                error_index: None,
                namespace: ns.clone(),
                pod_name: name.clone(),
                container: container_names.first().cloned(),
                prefer_previous: false,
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
        });
    }

    // Fetch pod logs concurrently with bounded concurrency
    let log_results: Vec<(LogFetchTask, Option<String>)> = stream::iter(log_tasks)
        .map(|task| {
            let client = client.clone();
            let log_config = &spec.log_config;
            let patterns = &patterns;
            async move {
                let snippet = fetch_pod_log_snippet(
                    &client,
                    &task.namespace,
                    &task.pod_name,
                    task.container.as_deref(),
                    log_config,
                    patterns,
                    task.prefer_previous,
                )
                .await;
                (task, snippet)
            }
        })
        .buffer_unordered(8)
        .collect()
        .await;

    for (task, snippet_opt) in log_results {
        if let Some(snippet) = snippet_opt {
            if let Some(idx) = task.error_index {
                errors[idx].log_snippet = Some(snippet);
            } else {
                errors.push(ErrorRecord {
                    id: make_error_id("pod", Some(&task.namespace), &task.pod_name, "log-error"),
                    severity: ErrorSeverity::Warning,
                    component: if task.is_control_plane {
                        ErrorComponent::ControlPlane
                    } else {
                        ErrorComponent::Logs
                    },
                    namespace: Some(task.namespace.clone()),
                    resource_kind: "Pod".to_string(),
                    resource_name: task.pod_name.clone(),
                    timestamp: now.clone(),
                    symptom: "Error pattern detected in container logs".to_string(),
                    events: task.pod_events,
                    log_snippet: Some(snippet),
                    suggested_commands: vec![format!(
                        "kubectl logs {} -n {} --tail=200",
                        task.pod_name, task.namespace
                    )],
                });
            }
        }
    }

    // 3. Workloads (Deployment, StatefulSet, DaemonSet, Job)
    let mut workload_summaries = Vec::new();
    let deployments = match deployments_res {
        Ok(items) => items,
        Err(err) => {
            warn!(kind = "Deployment", error = %err, "Failed to list Deployments");
            failed_kinds.insert("Deployment".to_string());
            Vec::new()
        }
    };
    for dep in deployments {
        let ns = dep.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, &spec.namespaces) {
            continue;
        }
        let name = dep.name_any();
        let desired = dep.spec.as_ref().and_then(|s| s.replicas).unwrap_or(1);
        let ready = dep.status.as_ref().and_then(|s| s.ready_replicas).unwrap_or(0);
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
                timestamp: now.clone(),
                symptom: symptom.clone(),
                events: lookup_events(&event_index, "Deployment", Some(&ns), &name),
                log_snippet: None,
                suggested_commands: vec![
                    format!("kubectl rollout status deployment/{name} -n {ns}"),
                    format!("kubectl describe deployment {name} -n {ns}"),
                ],
            });
            Some(symptom)
        } else {
            None
        };
        workload_summaries.push(WorkloadSummary {
            kind: "Deployment".to_string(),
            namespace: ns,
            name,
            desired,
            ready,
            healthy,
            issue,
        });
    }

    let statefulsets = match statefulsets_res {
        Ok(items) => items,
        Err(err) => {
            warn!(kind = "StatefulSet", error = %err, "Failed to list StatefulSets");
            failed_kinds.insert("StatefulSet".to_string());
            Vec::new()
        }
    };
    for sts in statefulsets {
        let ns = sts.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, &spec.namespaces) {
            continue;
        }
        let name = sts.name_any();
        let desired = sts.spec.as_ref().and_then(|s| s.replicas).unwrap_or(1);
        let ready = sts.status.as_ref().and_then(|s| s.ready_replicas).unwrap_or(0);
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
                timestamp: now.clone(),
                symptom: symptom.clone(),
                events: lookup_events(&event_index, "StatefulSet", Some(&ns), &name),
                log_snippet: None,
                suggested_commands: vec![format!("kubectl describe statefulset {name} -n {ns}")],
            });
            Some(symptom)
        } else {
            None
        };
        workload_summaries.push(WorkloadSummary {
            kind: "StatefulSet".to_string(),
            namespace: ns,
            name,
            desired,
            ready,
            healthy,
            issue,
        });
    }

    let daemonsets = match daemonsets_res {
        Ok(items) => items,
        Err(err) => {
            warn!(kind = "DaemonSet", error = %err, "Failed to list DaemonSets");
            failed_kinds.insert("DaemonSet".to_string());
            Vec::new()
        }
    };
    for ds in daemonsets {
        let ns = ds.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, &spec.namespaces) {
            continue;
        }
        let name = ds.name_any();
        let desired = ds
            .status
            .as_ref()
            .map(|s| s.desired_number_scheduled)
            .unwrap_or(0);
        let ready = ds
            .status
            .as_ref()
            .map(|s| s.number_ready)
            .unwrap_or(0);
        let unavailable = ds
            .status
            .as_ref()
            .and_then(|s| s.number_unavailable)
            .unwrap_or(0);
        let healthy = unavailable == 0;
        let issue = if !healthy {
            let symptom = format!("DaemonSet has {unavailable} unavailable pod(s)");
            errors.push(ErrorRecord {
                id: make_error_id("ds", Some(&ns), &name, "unavailable"),
                severity: ErrorSeverity::Warning,
                component: ErrorComponent::Workload,
                namespace: Some(ns.clone()),
                resource_kind: "DaemonSet".to_string(),
                resource_name: name.clone(),
                timestamp: now.clone(),
                symptom: symptom.clone(),
                events: lookup_events(&event_index, "DaemonSet", Some(&ns), &name),
                log_snippet: None,
                suggested_commands: vec![format!("kubectl describe daemonset {name} -n {ns}")],
            });
            Some(symptom)
        } else {
            None
        };
        workload_summaries.push(WorkloadSummary {
            kind: "DaemonSet".to_string(),
            namespace: ns,
            name,
            desired,
            ready,
            healthy,
            issue,
        });
    }

    let jobs = match jobs_res {
        Ok(items) => items,
        Err(err) => {
            warn!(kind = "Job", error = %err, "Failed to list Jobs");
            failed_kinds.insert("Job".to_string());
            Vec::new()
        }
    };
    for job in jobs {
        let ns = job.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, &spec.namespaces) {
            continue;
        }
        let name = job.name_any();
        let desired = job.spec.as_ref().and_then(|s| s.completions).unwrap_or(1);
        let failed = job.status.as_ref().and_then(|s| s.failed).unwrap_or(0);
        let succeeded = job.status.as_ref().and_then(|s| s.succeeded).unwrap_or(0);
        let has_failed_condition = job
            .status
            .as_ref()
            .and_then(|s| s.conditions.as_ref())
            .map(|conds| conds.iter().any(|c| c.type_ == "Failed" && c.status == "True"))
            .unwrap_or(false);
        let healthy = !has_failed_condition && !(failed > 0 && succeeded == 0);
        let issue = if !healthy {
            let symptom = format!("Job has {failed} failed attempt(s)");
            errors.push(ErrorRecord {
                id: make_error_id("job", Some(&ns), &name, "failed"),
                severity: ErrorSeverity::Warning,
                component: ErrorComponent::Workload,
                namespace: Some(ns.clone()),
                resource_kind: "Job".to_string(),
                resource_name: name.clone(),
                timestamp: now.clone(),
                symptom: symptom.clone(),
                events: lookup_events(&event_index, "Job", Some(&ns), &name),
                log_snippet: None,
                suggested_commands: vec![format!("kubectl describe job {name} -n {ns}")],
            });
            Some(symptom)
        } else {
            None
        };
        workload_summaries.push(WorkloadSummary {
            kind: "Job".to_string(),
            namespace: ns,
            name,
            desired,
            ready: succeeded,
            healthy,
            issue,
        });
    }

    // 4. Network (Services & Ingresses)
    let services = match services_res {
        Ok(items) => items,
        Err(err) => {
            warn!(kind = "Service", error = %err, "Failed to list Services");
            failed_kinds.insert("Service".to_string());
            Vec::new()
        }
    };
    let endpoints_ok = endpoints_res.is_ok();
    let endpoints_list = match endpoints_res {
        Ok(items) => items,
        Err(err) => {
            warn!(kind = "Endpoints", error = %err, "Failed to list Endpoints");
            failed_kinds.insert("Service".to_string());
            Vec::new()
        }
    };

    let mut ready_ep_map: HashMap<(String, String), usize> = HashMap::new();
    for ep in endpoints_list {
        let ns = ep.namespace().unwrap_or_else(|| "default".to_string());
        let name = ep.name_any();
        let count: usize = ep
            .subsets
            .unwrap_or_default()
            .into_iter()
            .map(|s| s.addresses.map(|a| a.len()).unwrap_or(0))
            .sum();
        ready_ep_map.insert((ns, name), count);
    }

    // Index services by (ns, name) -> set of ports for Ingress validation
    let mut service_ports: HashMap<(String, String), HashSet<i32>> = HashMap::new();
    let mut service_names_by_ns: HashMap<String, BTreeMap<String, HashSet<String>>> = HashMap::new();

    let mut service_summaries = Vec::new();
    let mut services_health = ResourceHealthCount::default();

    for svc in &services {
        let ns = svc.namespace().unwrap_or_else(|| "default".to_string());
        let name = svc.name_any();

        let mut port_nums = HashSet::new();
        let mut port_names = HashSet::new();
        if let Some(ports) = svc.spec.as_ref().and_then(|s| s.ports.as_ref()) {
            for p in ports {
                port_nums.insert(p.port);
                if let Some(pn) = &p.name {
                    port_names.insert(pn.clone());
                }
            }
        }
        service_ports.insert((ns.clone(), name.clone()), port_nums);
        service_names_by_ns
            .entry(ns.clone())
            .or_default()
            .insert(name.clone(), port_names);

        if !namespace_selected(&ns, &spec.namespaces) {
            continue;
        }

        let svc_type = svc
            .spec
            .as_ref()
            .and_then(|s| s.type_.clone())
            .unwrap_or_else(|| "ClusterIP".to_string());
        let has_selector = svc
            .spec
            .as_ref()
            .and_then(|s| s.selector.as_ref())
            .map(|m| !m.is_empty())
            .unwrap_or(false);
        let ready_endpoints = ready_ep_map.get(&(ns.clone(), name.clone())).copied().unwrap_or(0);
        let healthy = !endpoints_ok || !has_selector || svc_type == "ExternalName" || ready_endpoints > 0;

        if healthy {
            services_health.healthy += 1;
        } else {
            services_health.unhealthy += 1;
            errors.push(ErrorRecord {
                id: make_error_id("svc", Some(&ns), &name, "no-endpoints"),
                severity: ErrorSeverity::Critical,
                component: ErrorComponent::Network,
                namespace: Some(ns.clone()),
                resource_kind: "Service".to_string(),
                resource_name: name.clone(),
                timestamp: now.clone(),
                symptom: "Service has 0 Ready Endpoints (selector mismatch or Pods not Ready)".to_string(),
                events: lookup_events(&event_index, "Service", Some(&ns), &name),
                log_snippet: None,
                suggested_commands: vec![
                    format!("kubectl describe svc {name} -n {ns}"),
                    format!("kubectl get endpoints {name} -n {ns}"),
                ],
            });
        }

        service_summaries.push(ServiceSummary {
            namespace: ns,
            name,
            service_type: svc_type,
            cluster_ip: svc
                .spec
                .as_ref()
                .and_then(|s| s.cluster_ip.clone())
                .unwrap_or_else(|| "-".to_string()),
            ready_endpoints,
            healthy,
        });
    }

    let ingresses = match ingresses_res {
        Ok(items) => items,
        Err(err) => {
            warn!(kind = "Ingress", error = %err, "Failed to list Ingresses");
            failed_kinds.insert("Ingress".to_string());
            Vec::new()
        }
    };
    let mut ingress_summaries = Vec::new();

    for ing in &ingresses {
        let ns = ing.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, &spec.namespaces) {
            continue;
        }
        let name = ing.name_any();
        let mut hosts = Vec::new();
        let mut missing_backends = Vec::new();

        if let Some(rules) = ing.spec.as_ref().and_then(|s| s.rules.as_ref()) {
            for rule in rules {
                if let Some(h) = &rule.host {
                    hosts.push(h.clone());
                }
                if let Some(http) = &rule.http {
                    for path in &http.paths {
                        if let Some(svc_backend) = &path.backend.service {
                            let target_svc = &svc_backend.name;
                            let port_exists = match service_ports.get(&(ns.clone(), target_svc.clone())) {
                                None => {
                                    if !failed_kinds.contains("Service") {
                                        missing_backends.push(format!("Service '{target_svc}' not found"));
                                    }
                                    continue;
                                }
                                Some(ports) => {
                                    if let Some(p) = &svc_backend.port {
                                        if let Some(num) = p.number {
                                            ports.contains(&num)
                                        } else if let Some(pname) = &p.name {
                                            service_names_by_ns
                                                .get(&ns)
                                                .and_then(|m| m.get(target_svc))
                                                .map(|names| names.contains(pname))
                                                .unwrap_or(false)
                                        } else {
                                            true
                                        }
                                    } else {
                                        true
                                    }
                                }
                            };
                            if !port_exists {
                                missing_backends.push(format!(
                                    "Service '{target_svc}' missing target port"
                                ));
                            }
                        }
                    }
                }
            }
        }

        let healthy = missing_backends.is_empty();
        let issue = if healthy {
            None
        } else {
            let msg = missing_backends.join("; ");
            errors.push(ErrorRecord {
                id: make_error_id("ing", Some(&ns), &name, "broken-backend"),
                severity: ErrorSeverity::Warning,
                component: ErrorComponent::Network,
                namespace: Some(ns.clone()),
                resource_kind: "Ingress".to_string(),
                resource_name: name.clone(),
                timestamp: now.clone(),
                symptom: format!("Ingress backend invalid: {msg}"),
                events: lookup_events(&event_index, "Ingress", Some(&ns), &name),
                log_snippet: None,
                suggested_commands: vec![
                    format!("kubectl describe ingress {name} -n {ns}"),
                    format!("kubectl get svc -n {ns}"),
                ],
            });
            Some(msg)
        };

        ingress_summaries.push(IngressSummary {
            namespace: ns,
            name,
            hosts,
            healthy,
            issue,
        });
    }

    // 5. Storage (PVCs)
    let pvcs = match pvcs_res {
        Ok(items) => items,
        Err(err) => {
            warn!(kind = "PersistentVolumeClaim", error = %err, "Failed to list PVCs");
            failed_kinds.insert("PersistentVolumeClaim".to_string());
            Vec::new()
        }
    };
    let mut pvc_summaries = Vec::new();
    let mut pvcs_health = ResourceHealthCount::default();

    for pvc in &pvcs {
        let ns = pvc.namespace().unwrap_or_else(|| "default".to_string());
        if !namespace_selected(&ns, &spec.namespaces) {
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
            pvcs_health.healthy += 1;
        } else {
            pvcs_health.unhealthy += 1;
            let sev = if phase == "Lost" {
                ErrorSeverity::Critical
            } else {
                ErrorSeverity::Warning
            };
            errors.push(ErrorRecord {
                id: make_error_id("pvc", Some(&ns), &name, "unhealthy"),
                severity: sev,
                component: ErrorComponent::Storage,
                namespace: Some(ns.clone()),
                resource_kind: "PersistentVolumeClaim".to_string(),
                resource_name: name.clone(),
                timestamp: now.clone(),
                symptom: format!("PVC is in phase {phase}"),
                events: lookup_events(&event_index, "PersistentVolumeClaim", Some(&ns), &name),
                log_snippet: None,
                suggested_commands: vec![
                    format!("kubectl describe pvc {name} -n {ns}"),
                    "kubectl get storageclass".to_string(),
                ],
            });
        }

        let capacity = pvc
            .status
            .as_ref()
            .and_then(|s| s.capacity.as_ref())
            .and_then(|m| m.get("storage"))
            .map(|q| q.0.clone());

        pvc_summaries.push(PvcSummary {
            namespace: ns,
            name,
            phase,
            storage_class: pvc.spec.as_ref().and_then(|s| s.storage_class_name.clone()),
            capacity,
            healthy,
        });
    }

    let critical_count = errors
        .iter()
        .filter(|e| e.severity == ErrorSeverity::Critical)
        .count() as i32;
    let warning_count = errors
        .iter()
        .filter(|e| e.severity == ErrorSeverity::Warning)
        .count() as i32;

    let status = SystemMonitorStatus {
        nodes: nodes_health,
        pods: pods_health,
        services: services_health,
        pvcs: pvcs_health,
        active_errors: ErrorSummaryCount {
            critical: critical_count,
            warning: warning_count,
            total: critical_count + warning_count,
        },
        last_updated: Some(now),
    };

    CollectionOutcome {
        snapshot: MonitorSnapshot {
            status,
            errors,
            nodes: node_summaries,
            pods: pod_summaries,
            workloads: workload_summaries,
            services: service_summaries,
            ingresses: ingress_summaries,
            pvcs: pvc_summaries,
            active_monitor: None,
        },
        failed_kinds,
    }
}
