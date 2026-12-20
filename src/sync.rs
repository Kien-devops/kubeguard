use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use chrono::Utc;
use futures::StreamExt;
use k8s_openapi::{
    api::{
        coordination::v1::{Lease, LeaseSpec},
        core::v1::{Event, Node, Pod},
    },
    apimachinery::pkg::apis::meta::v1::MicroTime,
};
use kube::{
    api::{DeleteParams, ListParams, ObjectMeta, Patch, PatchParams, PostParams},
    runtime::watcher::{watcher, Config as WatcherConfig, Event as WatcherEvent},
    Api, Client, ResourceExt,
};
use serde_json::json;
use tokio::sync::{broadcast, mpsc, watch, RwLock};
use tracing::{debug, info, warn};

use crate::{
    collectors::collect_snapshot_with_status,
    crd::{
        ErrorSeverity, ErrorSummaryCount, Incident, IncidentSpec, SystemError, SystemErrorSpec,
        SystemMonitor, SystemMonitorSpec, SystemMonitorStatus,
    },
    k8s::{retry_k8s, DEFAULT_K8S_REQUEST_TIMEOUT, DEFAULT_K8S_RETRIES},
    lifecycle::FindingTracker,
    metrics::MetricsRegistry,
    models::{ActiveMonitorInfo, ErrorRecord, IncidentRecord, MonitorSnapshot},
    notify::NotificationDispatcher,
    rca::analyze_snapshot,
    validation::{normalize_monitor_spec, validate_monitor_spec},
};

const MANAGED_BY_LABEL_KEY: &str = "app.kubernetes.io/managed-by";
const MANAGED_BY_LABEL_VAL: &str = "kubeguard";
const FIELD_MANAGER: &str = "kubeguard-operator";
const LEADER_LEASE_NAME: &str = "kubeguard-leader";
const LEASE_DURATION_SECONDS: i32 = 15;
const LEASE_RENEW_INTERVAL: Duration = Duration::from_secs(5);
const MIN_EVENT_SCAN_COOLDOWN: Duration = Duration::from_secs(5);

/// Track `SystemMonitor` generations so status-only patches do not trigger rescan loops.
pub fn track_monitor_generation(
    generations: &mut HashMap<String, Option<i64>>,
    event: &WatcherEvent<SystemMonitor>,
) -> bool {
    match event {
        WatcherEvent::Init => {
            generations.clear();
            false
        }
        WatcherEvent::InitApply(mon) => {
            let key = format!("{}/{}", mon.namespace().unwrap_or_default(), mon.name_any());
            generations.insert(key, mon.metadata.generation);
            false
        }
        WatcherEvent::InitDone => true,
        WatcherEvent::Apply(mon) => {
            let key = format!("{}/{}", mon.namespace().unwrap_or_default(), mon.name_any());
            let new_gen = mon.metadata.generation;
            match generations.get(&key) {
                Some(prev) if *prev == new_gen => false,
                _ => {
                    generations.insert(key, new_gen);
                    true
                }
            }
        }
        WatcherEvent::Delete(mon) => {
            let key = format!("{}/{}", mon.namespace().unwrap_or_default(), mon.name_any());
            generations.remove(&key);
            true
        }
    }
}

/// Compare two `SystemErrorSpec`s ignoring volatile scan timestamps and occurrence counters.
pub fn system_error_spec_changed(existing: &SystemErrorSpec, desired: &SystemErrorSpec) -> bool {
    existing.severity != desired.severity
        || existing.component != desired.component
        || existing.namespace != desired.namespace
        || existing.resource_kind != desired.resource_kind
        || existing.resource_name != desired.resource_name
        || existing.symptom != desired.symptom
        || existing.events != desired.events
        || existing.log_snippet != desired.log_snippet
        || existing.suggested_commands != desired.suggested_commands
        || existing.fingerprint != desired.fingerprint
        || existing.resolved_at != desired.resolved_at
        || existing.status != desired.status
        || existing.confidence != desired.confidence
        || existing.impact != desired.impact
        || existing.evidence_refs != desired.evidence_refs
        || existing.related_resources != desired.related_resources
        || existing.recommended_actions != desired.recommended_actions
        || existing.runbook_url != desired.runbook_url
}

/// Compare two `IncidentSpec`s ignoring volatile timeline window timestamps.
pub fn incident_spec_changed(existing: &IncidentSpec, desired: &IncidentSpec) -> bool {
    existing.title != desired.title
        || existing.severity != desired.severity
        || existing.namespace != desired.namespace
        || existing.phase != desired.phase
        || existing.root_cause_candidates != desired.root_cause_candidates
        || existing.confidence != desired.confidence
        || existing.finding_refs != desired.finding_refs
        || existing.related_resources != desired.related_resources
        || existing.evidence_count != desired.evidence_count
        || existing.recommended_actions != desired.recommended_actions
        || existing.fingerprint != desired.fingerprint
}

/// Optional runtime hooks for metrics history sampling and kill-switch-gated auto-remediation.
#[derive(Clone)]
pub struct MonitorOpsHooks {
    pub metrics_history: Arc<RwLock<crate::api::MetricsHistoryStore>>,
    pub remediation_policy: Arc<RwLock<crate::models::RemediationPolicy>>,
    pub auto_remediation_policy: Arc<RwLock<crate::models::AutoRemediationPolicy>>,
    pub mutation_audit: Arc<RwLock<std::collections::VecDeque<crate::models::MutationAuditEntry>>>,
}

/// Sliding-window rate limiter and per-target cooldown tracker for auto-remediation.
#[derive(Debug, Default)]
pub struct AutoRemediationLimiter {
    pub last_target_action: std::collections::HashMap<String, i64>,
    pub recent_actions: std::collections::VecDeque<i64>,
}

impl AutoRemediationLimiter {
    pub fn can_execute(
        &mut self,
        target_key: &str,
        now_epoch: i64,
        cooldown_seconds: u64,
        max_per_hour: usize,
    ) -> bool {
        let one_hour_ago = now_epoch.saturating_sub(3600);
        while let Some(&front) = self.recent_actions.front() {
            if front < one_hour_ago {
                self.recent_actions.pop_front();
            } else {
                break;
            }
        }
        if self.recent_actions.len() >= max_per_hour {
            return false;
        }
        if let Some(&last) = self.last_target_action.get(target_key) {
            if now_epoch.saturating_sub(last) < cooldown_seconds as i64 {
                return false;
            }
        }
        true
    }

    pub fn record(&mut self, target_key: &str, now_epoch: i64) {
        self.last_target_action
            .insert(target_key.to_string(), now_epoch);
        self.recent_actions.push_back(now_epoch);
    }
}

async fn evaluate_auto_remediations(
    client: &Client,
    snap: &MonitorSnapshot,
    hooks: &MonitorOpsHooks,
    limiter: &mut AutoRemediationLimiter,
) {
    let rem_enabled = hooks.remediation_policy.read().await.enabled;
    let auto = hooks.auto_remediation_policy.read().await.clone();
    if !rem_enabled || !auto.enabled || auto.kill_switch {
        return;
    }

    let now_epoch = Utc::now().timestamp();
    let ns_allowed = |ns: &str| -> bool {
        if matches!(
            ns,
            "kube-system" | "kube-public" | "kube-node-lease" | "kubeguard-system"
        ) {
            return false;
        }
        auto.allowed_namespaces.is_empty() || auto.allowed_namespaces.iter().any(|a| a == ns)
    };

    if auto.allowed_rules.iter().any(|r| r == "delete_evicted_pod") {
        for pod in &snap.pods {
            let is_evicted = pod
                .issue
                .as_deref()
                .map(|i| i.to_ascii_lowercase().contains("evicted"))
                .unwrap_or(false)
                || pod.phase.eq_ignore_ascii_case("Evicted");
            if !is_evicted || !ns_allowed(&pod.namespace) {
                continue;
            }
            let key = format!("delete_evicted_pod:{}/{}", pod.namespace, pod.name);
            if !limiter.can_execute(&key, now_epoch, auto.cooldown_seconds, auto.max_actions_per_hour)
            {
                continue;
            }
            let api: Api<Pod> = Api::namespaced(client.clone(), &pod.namespace);
            let res = api.delete(&pod.name, &DeleteParams::default()).await;
            let (status, summary) = match res {
                Ok(_) => {
                    limiter.record(&key, now_epoch);
                    (
                        "ok",
                        format!("Auto-remediated: deleted evicted Pod {}/{}", pod.namespace, pod.name),
                    )
                }
                Err(e) => (
                    "error",
                    format!("Auto-remediation failed deleting Pod {}/{}: {e}", pod.namespace, pod.name),
                ),
            };
            push_ops_audit(
                &hooks.mutation_audit,
                "AutoRemediation",
                "Pod",
                Some(&pod.namespace),
                &pod.name,
                status,
                summary,
            )
            .await;
        }
    }

    if auto
        .allowed_rules
        .iter()
        .any(|r| r == "restart_crashloop_workload")
    {
        for w in &snap.workloads {
            if w.kind != "Deployment" || !ns_allowed(&w.namespace) {
                continue;
            }
            let has_crashloop = snap.pods.iter().any(|p| {
                p.namespace == w.namespace
                    && p.owner_name.as_deref().map(|o| o.starts_with(&w.name)).unwrap_or(false)
                    && p.issue
                        .as_deref()
                        .map(|i| i.contains("CrashLoopBackOff"))
                        .unwrap_or(false)
            });
            if !has_crashloop {
                continue;
            }
            let key = format!("restart_crashloop_workload:{}/{}", w.namespace, w.name);
            if !limiter.can_execute(&key, now_epoch, auto.cooldown_seconds, auto.max_actions_per_hour)
            {
                continue;
            }
            let record = crate::models::RemediationRecord {
                id: format!("auto-{now_epoch}"),
                action: crate::crd::RemediationAction::RestartRollout,
                target_kind: "Deployment".to_string(),
                target_namespace: Some(w.namespace.clone()),
                target_name: w.name.clone(),
                replicas: None,
                reason: "Auto-remediation: CrashLoopBackOff detected".to_string(),
                incident_ref: None,
                approval_status: crate::crd::ApprovalStatus::Approved,
                phase: crate::crd::RemediationPhase::Approved,
                created_at: Utc::now().to_rfc3339(),
                executed_at: None,
                message: None,
                audit_log: Vec::new(),
            };
            let res = crate::remediation::execute_cluster_remediation(client, &record).await;
            let (status, summary) = match res {
                Ok(msg) => {
                    limiter.record(&key, now_epoch);
                    ("ok", format!("Auto-remediated: {msg}"))
                }
                Err(e) => ("error", format!("Auto-remediation restart failed: {e}")),
            };
            push_ops_audit(
                &hooks.mutation_audit,
                "AutoRemediation",
                "Deployment",
                Some(&w.namespace),
                &w.name,
                status,
                summary,
            )
            .await;
        }
    }
}

async fn push_ops_audit(
    audit: &Arc<RwLock<std::collections::VecDeque<crate::models::MutationAuditEntry>>>,
    action: &str,
    kind: &str,
    namespace: Option<&str>,
    name: &str,
    status: &str,
    summary: String,
) {
    let mut guard = audit.write().await;
    guard.push_front(crate::models::MutationAuditEntry {
        id: format!("aud-{}", Utc::now().timestamp_nanos_opt().unwrap_or(0)),
        timestamp: Utc::now().to_rfc3339(),
        action: action.to_string(),
        kind: kind.to_string(),
        namespace: namespace.map(str::to_string),
        name: name.to_string(),
        dry_run: false,
        status: status.to_string(),
        summary,
        diff_preview: None,
    });
    while guard.len() > 200 {
        guard.pop_back();
    }
}

/// Spawn Kubernetes watchers and the periodic/event-driven reconciliation loop.
/// Returns the manual rescan `mpsc::Sender<()>` so API/remediation triggers bypass event cooldown.
pub fn spawn_monitor_loop(
    client: Client,
    default_namespace: String,
    snapshot: Arc<RwLock<Arc<MonitorSnapshot>>>,
    snapshot_json: Arc<RwLock<(Arc<MonitorSnapshot>, Arc<String>)>>,
    updates_tx: broadcast::Sender<Arc<MonitorSnapshot>>,
    metrics: MetricsRegistry,
    silences: Arc<RwLock<std::collections::HashMap<String, crate::models::IncidentSilence>>>,
    shutdown_rx: watch::Receiver<bool>,
) -> mpsc::Sender<()> {
    spawn_monitor_loop_with_ops(
        client,
        default_namespace,
        snapshot,
        snapshot_json,
        updates_tx,
        metrics,
        silences,
        None,
        shutdown_rx,
    )
}

/// Spawn the monitor loop with optional metrics history and auto-remediation hooks.
#[allow(clippy::too_many_arguments)]
pub fn spawn_monitor_loop_with_ops(
    client: Client,
    default_namespace: String,
    snapshot: Arc<RwLock<Arc<MonitorSnapshot>>>,
    snapshot_json: Arc<RwLock<(Arc<MonitorSnapshot>, Arc<String>)>>,
    updates_tx: broadcast::Sender<Arc<MonitorSnapshot>>,
    metrics: MetricsRegistry,
    silences: Arc<RwLock<std::collections::HashMap<String, crate::models::IncidentSilence>>>,
    ops_hooks: Option<MonitorOpsHooks>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> mpsc::Sender<()> {
    let (manual_tx, mut manual_rx) = mpsc::channel::<()>(16);
    let (event_tx, mut event_rx) = mpsc::channel::<()>(32);

    let is_leader = spawn_leader_election(
        client.clone(),
        default_namespace.clone(),
        metrics.clone(),
        shutdown_rx.clone(),
    );

    spawn_resource_watcher::<Pod>(
        client.clone(),
        event_tx.clone(),
        "Pod",
        WatcherConfig::default(),
        shutdown_rx.clone(),
    );
    spawn_resource_watcher::<Node>(
        client.clone(),
        event_tx.clone(),
        "Node",
        WatcherConfig::default(),
        shutdown_rx.clone(),
    );
    spawn_warning_event_watcher(client.clone(), event_tx.clone(), shutdown_rx.clone());
    spawn_system_monitor_watcher(client.clone(), event_tx, shutdown_rx.clone());

    let manual_tx_init = manual_tx.clone();
    tokio::spawn(async move {
        let _ = manual_tx_init.try_send(());
        let mut scan_interval = Duration::from_secs(30);
        let mut tracker = FindingTracker::new();
        let mut notifier = NotificationDispatcher::from_env();
        let mut auto_limiter = AutoRemediationLimiter::default();
        let mut last_scan_finished: Option<tokio::time::Instant> = None;

        // Best-effort hydration of FindingTracker from existing SystemError CRs on startup
        {
            let se_api: Api<SystemError> = Api::all(client.clone());
            let lp = ListParams::default()
                .labels(&format!("{MANAGED_BY_LABEL_KEY}={MANAGED_BY_LABEL_VAL}"));
            match retry_k8s(
                "hydrate_system_errors",
                DEFAULT_K8S_REQUEST_TIMEOUT,
                1,
                || se_api.list(&lp),
            )
            .await
            {
                Ok(list) => {
                    tracker.hydrate_from_crds(&list.items);
                    if !list.items.is_empty() {
                        info!(
                            count = list.items.len(),
                            "Hydrated FindingTracker from existing SystemError CRs"
                        );
                    }
                }
                Err(err) => {
                    debug!(error = %err, "Skipping FindingTracker CRD hydration on startup");
                }
            }
        }

        loop {
            if *shutdown_rx.borrow() {
                break;
            }

            let mut is_manual = false;
            tokio::select! {
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                    continue;
                }
                Some(_) = manual_rx.recv() => {
                    while manual_rx.try_recv().is_ok() {}
                    while event_rx.try_recv().is_ok() {}
                    is_manual = true;
                }
                Some(_) = event_rx.recv() => {
                    tokio::select! {
                        res = shutdown_rx.changed() => {
                            if res.is_err() || *shutdown_rx.borrow() {
                                break;
                            }
                        }
                        Some(_) = manual_rx.recv() => {
                            while manual_rx.try_recv().is_ok() {}
                            is_manual = true;
                        }
                        _ = tokio::time::sleep(Duration::from_millis(750)) => {}
                    }
                    while event_rx.try_recv().is_ok() {}
                }
                _ = tokio::time::sleep(scan_interval) => {}
            }

            if *shutdown_rx.borrow() {
                break;
            }

            if !is_manual {
                if let Some(last) = last_scan_finished {
                    let elapsed = last.elapsed();
                    if elapsed < MIN_EVENT_SCAN_COOLDOWN {
                        let wait = MIN_EVENT_SCAN_COOLDOWN - elapsed;
                        tokio::select! {
                            res = shutdown_rx.changed() => {
                                if res.is_err() || *shutdown_rx.borrow() {
                                    break;
                                }
                            }
                            Some(_) = manual_rx.recv() => {
                                while manual_rx.try_recv().is_ok() {}
                            }
                            _ = tokio::time::sleep(wait) => {}
                        }
                        while event_rx.try_recv().is_ok() {}
                    }
                }
            }

            if *shutdown_rx.borrow() {
                break;
            }

            let (active_monitor, raw_spec) =
                load_active_monitor_spec(&client, &default_namespace).await;
            if let Err(err) = validate_monitor_spec(&raw_spec) {
                warn!(error = %err, "SystemMonitor spec validation warning; clamping to safe bounds");
            }
            let active_spec = normalize_monitor_spec(&raw_spec);
            scan_interval = Duration::from_secs(active_spec.scan_interval_seconds as u64);

            let mut outcome = collect_snapshot_with_status(&client, &active_spec, &metrics).await;

            let now = outcome
                .snapshot
                .status
                .last_updated
                .clone()
                .unwrap_or_else(|| Utc::now().to_rfc3339());
            outcome.snapshot.errors = tracker.apply(outcome.snapshot.errors, &now);

            let critical_count = outcome
                .snapshot
                .errors
                .iter()
                .filter(|e| e.severity == ErrorSeverity::Critical)
                .count() as i32;
            let warning_count = outcome
                .snapshot
                .errors
                .iter()
                .filter(|e| e.severity == ErrorSeverity::Warning)
                .count() as i32;
            outcome.snapshot.status.active_errors = ErrorSummaryCount {
                critical: critical_count,
                warning: warning_count,
                total: critical_count + warning_count,
            };

            analyze_snapshot(&mut outcome.snapshot, &outcome.replicaset_owners);

            if !outcome.snapshot.incidents.is_empty() {
                info!(
                    audit = "rca_generated",
                    incidents = outcome.snapshot.incidents.len(),
                    findings = outcome.snapshot.errors.len(),
                    "Generated deterministic RCA incidents"
                );
            }

            metrics
                .active_findings
                .store(outcome.snapshot.errors.len() as i64, Ordering::Relaxed);
            metrics
                .active_incidents
                .store(outcome.snapshot.incidents.len() as i64, Ordering::Relaxed);

            let leader = is_leader.load(Ordering::Acquire);
            outcome.snapshot.active_monitor = Some(ActiveMonitorInfo {
                name: active_monitor
                    .as_ref()
                    .map(|m| m.name_any())
                    .unwrap_or_else(|| "default".to_string()),
                namespace: active_monitor
                    .as_ref()
                    .and_then(|m| m.namespace())
                    .unwrap_or_else(|| default_namespace.clone()),
                namespaces: active_spec.namespaces.clone(),
                scan_interval_seconds: active_spec.scan_interval_seconds,
                is_leader: leader,
            });

            {
                let silences_guard = silences.read().await;
                crate::api::errors::apply_silences_to_snapshot(
                    &mut outcome.snapshot,
                    &silences_guard,
                );
            }

            if leader && !*shutdown_rx.borrow() {
                reconcile_system_errors(
                    &client,
                    &default_namespace,
                    &outcome.snapshot.errors,
                    &outcome.failed_kinds,
                    &metrics,
                )
                .await;
                reconcile_incidents(
                    &client,
                    &default_namespace,
                    &outcome.snapshot.incidents,
                    &outcome.failed_kinds,
                    &metrics,
                )
                .await;
                if let Some(mon) = active_monitor.as_ref() {
                    reconcile_monitor_status(&client, mon, &outcome.snapshot.status, &metrics)
                        .await;
                }
                notifier
                    .notify_incidents(&outcome.snapshot.incidents, &outcome.snapshot.errors)
                    .await;
                if let Some(hooks) = ops_hooks.as_ref() {
                    evaluate_auto_remediations(&client, &outcome.snapshot, hooks, &mut auto_limiter)
                        .await;
                }
            } else {
                debug!("Standby replica or shutting down: skipping CRD write reconciliation");
            }

            if let Some(hooks) = ops_hooks.as_ref() {
                let ts = Utc::now().to_rfc3339();
                hooks
                    .metrics_history
                    .write()
                    .await
                    .record_snapshot(&outcome.snapshot, &ts);
            }

            let shared_snapshot = Arc::new(outcome.snapshot);
            let serialized_json = Arc::new(
                serde_json::to_string(&*shared_snapshot).unwrap_or_else(|_| "{}".to_string()),
            );
            {
                let mut guard = snapshot.write().await;
                *guard = shared_snapshot.clone();
            }
            {
                let mut json_guard = snapshot_json.write().await;
                *json_guard = (shared_snapshot.clone(), serialized_json);
            }
            let _ = updates_tx.send(shared_snapshot);
            last_scan_finished = Some(tokio::time::Instant::now());
        }
    });

    manual_tx
}

fn spawn_leader_election(
    client: Client,
    namespace: String,
    metrics: MetricsRegistry,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Arc<AtomicBool> {
    let is_leader = Arc::new(AtomicBool::new(false));
    let flag = is_leader.clone();
    let base_host = std::env::var("HOSTNAME")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "kubeguard".to_string());
    let holder_id = format!(
        "{base_host}-{}-{:x}",
        std::process::id(),
        Utc::now().timestamp_subsec_nanos()
    );

    tokio::spawn(async move {
        let api: Api<Lease> = Api::namespaced(client, &namespace);
        loop {
            if *shutdown_rx.borrow() {
                break;
            }
            let acquired = try_acquire_or_renew_lease(&api, &namespace, &holder_id).await;
            let prev = flag.swap(acquired, Ordering::Release);
            metrics.is_leader.store(acquired, Ordering::Relaxed);
            if acquired && !prev {
                info!(audit = "leader_acquired", holder = %holder_id, namespace = %namespace, "Acquired KubeGuard leader lease");
            } else if !acquired && prev {
                warn!(audit = "leader_lost", holder = %holder_id, namespace = %namespace, "Lost KubeGuard leader lease");
            }

            tokio::select! {
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
                _ = tokio::time::sleep(LEASE_RENEW_INTERVAL) => {}
            }
        }

        if flag.swap(false, Ordering::Release) {
            metrics.is_leader.store(false, Ordering::Relaxed);
            release_leader_lease(&api, &holder_id).await;
            info!(audit = "leader_released", holder = %holder_id, namespace = %namespace, "Released KubeGuard leader lease on shutdown");
        }
    });

    is_leader
}

async fn release_leader_lease(api: &Api<Lease>, holder_id: &str) {
    if let Ok(Ok(Some(mut lease))) =
        tokio::time::timeout(Duration::from_secs(5), api.get_opt(LEADER_LEASE_NAME)).await
    {
        if let Some(spec) = lease.spec.as_mut() {
            if spec.holder_identity.as_deref() == Some(holder_id) {
                spec.holder_identity = None;
                spec.lease_duration_seconds = Some(0);
                spec.renew_time = Some(MicroTime(Utc::now()));
                let _ = tokio::time::timeout(
                    Duration::from_secs(5),
                    api.replace(LEADER_LEASE_NAME, &PostParams::default(), &lease),
                )
                .await;
            }
        }
    }
}

async fn try_acquire_or_renew_lease(api: &Api<Lease>, namespace: &str, holder_id: &str) -> bool {
    let now = Utc::now();
    let now_micro = MicroTime(now);

    match retry_k8s("get_leader_lease", DEFAULT_K8S_REQUEST_TIMEOUT, 1, || {
        api.get_opt(LEADER_LEASE_NAME)
    })
    .await
    {
        Ok(None) => {
            let lease = Lease {
                metadata: ObjectMeta {
                    name: Some(LEADER_LEASE_NAME.to_string()),
                    namespace: Some(namespace.to_string()),
                    ..Default::default()
                },
                spec: Some(LeaseSpec {
                    holder_identity: Some(holder_id.to_string()),
                    lease_duration_seconds: Some(LEASE_DURATION_SECONDS),
                    acquire_time: Some(now_micro.clone()),
                    renew_time: Some(now_micro),
                    lease_transitions: Some(0),
                    ..Default::default()
                }),
            };
            match tokio::time::timeout(
                DEFAULT_K8S_REQUEST_TIMEOUT,
                api.create(&PostParams::default(), &lease),
            )
            .await
            {
                Ok(Ok(_)) => true,
                Ok(Err(err)) => {
                    debug!(error = %err, "Failed to create leader Lease");
                    false
                }
                Err(_) => {
                    debug!("Timed out creating leader Lease");
                    false
                }
            }
        }
        Ok(Some(mut lease)) => {
            let spec = lease.spec.get_or_insert_with(LeaseSpec::default);
            let current_holder = spec.holder_identity.as_deref().unwrap_or("");
            let duration_secs = i64::from(
                spec.lease_duration_seconds
                    .unwrap_or(LEASE_DURATION_SECONDS),
            );
            let expired = spec
                .renew_time
                .as_ref()
                .map(|t| (now - t.0).num_seconds() >= duration_secs)
                .unwrap_or(true);

            if current_holder == holder_id || expired {
                let changing_holder = current_holder != holder_id;
                spec.holder_identity = Some(holder_id.to_string());
                spec.lease_duration_seconds = Some(LEASE_DURATION_SECONDS);
                spec.renew_time = Some(now_micro.clone());
                if changing_holder {
                    spec.acquire_time = Some(now_micro);
                    spec.lease_transitions = Some(spec.lease_transitions.unwrap_or(0) + 1);
                }
                match tokio::time::timeout(
                    DEFAULT_K8S_REQUEST_TIMEOUT,
                    api.replace(LEADER_LEASE_NAME, &PostParams::default(), &lease),
                )
                .await
                {
                    Ok(Ok(_)) => true,
                    Ok(Err(err)) => {
                        debug!(error = %err, "Failed to renew/acquire leader Lease");
                        false
                    }
                    Err(_) => {
                        debug!("Timed out renewing/acquiring leader Lease");
                        false
                    }
                }
            } else {
                false
            }
        }
        Err(err) => {
            debug!(error = %err, "Failed to read leader Lease; stepping down");
            false
        }
    }
}

fn spawn_resource_watcher<K>(
    client: Client,
    notify_tx: mpsc::Sender<()>,
    label: &'static str,
    config: WatcherConfig,
    mut shutdown_rx: watch::Receiver<bool>,
) where
    K: kube::Resource<DynamicType = ()>
        + Clone
        + std::fmt::Debug
        + serde::de::DeserializeOwned
        + Send
        + 'static,
{
    tokio::spawn(async move {
        let api: Api<K> = Api::all(client);
        let mut stream = Box::pin(watcher(api, config));
        loop {
            tokio::select! {
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
                item = stream.next() => {
                    match item {
                        Some(Ok(WatcherEvent::Apply(_) | WatcherEvent::Delete(_) | WatcherEvent::InitDone)) => {
                            let _ = notify_tx.try_send(());
                        }
                        Some(Ok(_)) => {}
                        Some(Err(err)) => {
                            debug!(resource = label, error = %err, "Watcher stream error (retrying)");
                            tokio::select! {
                                res = shutdown_rx.changed() => {
                                    if res.is_err() || *shutdown_rx.borrow() {
                                        break;
                                    }
                                }
                                _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                            }
                        }
                        None => break,
                    }
                }
            }
        }
    });
}

fn spawn_warning_event_watcher(
    client: Client,
    notify_tx: mpsc::Sender<()>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        let api: Api<Event> = Api::all(client);
        let config = WatcherConfig::default().fields("type=Warning");
        let mut stream = Box::pin(watcher(api, config));
        loop {
            tokio::select! {
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
                item = stream.next() => {
                    match item {
                        Some(Ok(WatcherEvent::Apply(ev))) => {
                            if ev.type_.as_deref() == Some("Warning") {
                                let _ = notify_tx.try_send(());
                            }
                        }
                        Some(Ok(WatcherEvent::InitDone)) => {
                            let _ = notify_tx.try_send(());
                        }
                        Some(Ok(_)) => {}
                        Some(Err(err)) => {
                            debug!(resource = "Event", error = %err, "Warning event watcher error (retrying)");
                            tokio::select! {
                                res = shutdown_rx.changed() => {
                                    if res.is_err() || *shutdown_rx.borrow() {
                                        break;
                                    }
                                }
                                _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                            }
                        }
                        None => break,
                    }
                }
            }
        }
    });
}

fn spawn_system_monitor_watcher(
    client: Client,
    notify_tx: mpsc::Sender<()>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        let api: Api<SystemMonitor> = Api::all(client);
        let mut stream = Box::pin(watcher(api, WatcherConfig::default()));
        let mut generations: HashMap<String, Option<i64>> = HashMap::new();
        loop {
            tokio::select! {
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
                item = stream.next() => {
                    match item {
                        Some(Ok(event)) => {
                            if track_monitor_generation(&mut generations, &event) {
                                let _ = notify_tx.try_send(());
                            }
                        }
                        Some(Err(err)) => {
                            debug!(resource = "SystemMonitor", error = %err, "SystemMonitor watcher error (retrying)");
                            tokio::select! {
                                res = shutdown_rx.changed() => {
                                    if res.is_err() || *shutdown_rx.borrow() {
                                        break;
                                    }
                                }
                                _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                            }
                        }
                        None => break,
                    }
                }
            }
        }
    });
}

async fn load_active_monitor_spec(
    client: &Client,
    default_namespace: &str,
) -> (Option<SystemMonitor>, SystemMonitorSpec) {
    let api: Api<SystemMonitor> = Api::all(client.clone());
    let lp = ListParams::default();
    match retry_k8s(
        "list_systemmonitors",
        DEFAULT_K8S_REQUEST_TIMEOUT,
        DEFAULT_K8S_RETRIES,
        || api.list(&lp),
    )
    .await
    {
        Ok(list) => {
            let mut monitors = list.items;
            if monitors.is_empty() {
                return (None, SystemMonitorSpec::default());
            }

            monitors.sort_by(|a, b| {
                let a_pref = a.namespace().as_deref() == Some(default_namespace)
                    && a.name_any() == "cluster-default";
                let b_pref = b.namespace().as_deref() == Some(default_namespace)
                    && b.name_any() == "cluster-default";
                b_pref
                    .cmp(&a_pref)
                    .then_with(|| {
                        a.metadata
                            .creation_timestamp
                            .cmp(&b.metadata.creation_timestamp)
                    })
                    .then_with(|| a.namespace().cmp(&b.namespace()))
                    .then_with(|| a.name_any().cmp(&b.name_any()))
            });

            if monitors.len() > 1 {
                let active = &monitors[0];
                warn!(
                    count = monitors.len(),
                    active_name = %active.name_any(),
                    active_namespace = %active.namespace().unwrap_or_default(),
                    "Multiple SystemMonitor CRs found; using single active CR"
                );
            }

            let active = monitors.into_iter().next();
            let spec = active.as_ref().map(|m| m.spec.clone()).unwrap_or_default();
            (active, spec)
        }
        Err(err) => {
            debug!(error = %err, "Could not list SystemMonitor CRs; using default spec");
            (None, SystemMonitorSpec::default())
        }
    }
}

async fn reconcile_system_errors(
    client: &Client,
    default_namespace: &str,
    errors: &[ErrorRecord],
    failed_kinds: &HashSet<String>,
    metrics: &MetricsRegistry,
) {
    let all_api: Api<SystemError> = Api::all(client.clone());
    let lp =
        ListParams::default().labels(&format!("{MANAGED_BY_LABEL_KEY}={MANAGED_BY_LABEL_VAL}"));

    let existing = match retry_k8s("list_systemerrors", DEFAULT_K8S_REQUEST_TIMEOUT, 1, || {
        all_api.list(&lp)
    })
    .await
    {
        Ok(list) => list.items,
        Err(err) => {
            debug!(error = %err, "SystemError CRD not available or unreadable; skipping CR sync");
            return;
        }
    };

    let mut existing_map: HashMap<(String, String), SystemError> = HashMap::new();
    for item in existing {
        let ns = item
            .namespace()
            .unwrap_or_else(|| default_namespace.to_string());
        existing_map.insert((ns, item.name_any()), item);
    }

    let mut desired_keys: HashSet<(String, String)> = HashSet::new();

    for err in errors {
        let target_ns = err
            .namespace
            .clone()
            .unwrap_or_else(|| default_namespace.to_string());
        let key = (target_ns.clone(), err.id.clone());
        desired_keys.insert(key.clone());

        let desired_spec = err.to_crd_spec();
        if let Some(existing_cr) = existing_map.get(&key) {
            if !system_error_spec_changed(&existing_cr.spec, &desired_spec) {
                continue;
            }
        }

        let mut labels = BTreeMap::new();
        labels.insert(
            MANAGED_BY_LABEL_KEY.to_string(),
            MANAGED_BY_LABEL_VAL.to_string(),
        );

        let cr = SystemError {
            metadata: ObjectMeta {
                name: Some(err.id.clone()),
                namespace: Some(target_ns.clone()),
                labels: Some(labels),
                ..Default::default()
            },
            spec: desired_spec,
        };

        let ns_api: Api<SystemError> = Api::namespaced(client.clone(), &target_ns);
        let pp = PatchParams::apply(FIELD_MANAGER).force();
        match tokio::time::timeout(
            DEFAULT_K8S_REQUEST_TIMEOUT,
            ns_api.patch(&err.id, &pp, &Patch::Apply(&cr)),
        )
        .await
        {
            Ok(Ok(_)) => {}
            Ok(Err(kube::Error::Api(resp)))
                if resp.code == 403 && resp.message.contains("being terminated") =>
            {
                debug!(kind = "SystemError", name = %err.id, namespace = %target_ns, "Namespace is terminating; skipping SystemError apply");
            }
            Ok(Err(e)) => {
                metrics
                    .reconciliation_errors_total
                    .fetch_add(1, Ordering::Relaxed);
                warn!(audit = "cr_apply_failed", kind = "SystemError", name = %err.id, namespace = %target_ns, error = %e);
            }
            Err(_) => {
                metrics
                    .reconciliation_errors_total
                    .fetch_add(1, Ordering::Relaxed);
                warn!(audit = "cr_apply_timeout", kind = "SystemError", name = %err.id, namespace = %target_ns, "Timed out applying SystemError CR");
            }
        }
    }

    for (key, existing_cr) in existing_map {
        if !desired_keys.contains(&key) {
            if failed_kinds.contains(&existing_cr.spec.resource_kind) {
                debug!(
                    name = %key.1,
                    namespace = %key.0,
                    kind = %existing_cr.spec.resource_kind,
                    "Preserving SystemError CR because resource list failed in this cycle"
                );
                continue;
            }
            let (ns, name) = key;
            let ns_api: Api<SystemError> = Api::namespaced(client.clone(), &ns);
            match tokio::time::timeout(
                DEFAULT_K8S_REQUEST_TIMEOUT,
                ns_api.delete(&name, &DeleteParams::default()),
            )
            .await
            {
                Ok(Ok(_)) => {
                    info!(audit = "cr_deleted", kind = "SystemError", %name, namespace = %ns, "Deleted resolved SystemError CR");
                }
                Ok(Err(kube::Error::Api(resp))) if resp.code == 404 => {}
                Ok(Err(e)) => {
                    metrics
                        .reconciliation_errors_total
                        .fetch_add(1, Ordering::Relaxed);
                    warn!(audit = "cr_delete_failed", kind = "SystemError", %name, namespace = %ns, error = %e);
                }
                Err(_) => {
                    metrics
                        .reconciliation_errors_total
                        .fetch_add(1, Ordering::Relaxed);
                    warn!(audit = "cr_delete_timeout", kind = "SystemError", %name, namespace = %ns, "Timed out deleting SystemError CR");
                }
            }
        }
    }
}

async fn reconcile_incidents(
    client: &Client,
    default_namespace: &str,
    incidents: &[IncidentRecord],
    failed_kinds: &HashSet<String>,
    metrics: &MetricsRegistry,
) {
    let all_api: Api<Incident> = Api::all(client.clone());
    let lp =
        ListParams::default().labels(&format!("{MANAGED_BY_LABEL_KEY}={MANAGED_BY_LABEL_VAL}"));

    let existing = match retry_k8s("list_incidents", DEFAULT_K8S_REQUEST_TIMEOUT, 1, || {
        all_api.list(&lp)
    })
    .await
    {
        Ok(list) => list.items,
        Err(err) => {
            debug!(error = %err, "Incident CRD not available or unreadable; skipping Incident sync");
            return;
        }
    };

    let mut existing_map: HashMap<(String, String), Incident> = HashMap::new();
    for item in existing {
        let ns = item
            .namespace()
            .unwrap_or_else(|| default_namespace.to_string());
        existing_map.insert((ns, item.name_any()), item);
    }

    let mut desired_keys: HashSet<(String, String)> = HashSet::new();

    for inc in incidents {
        let target_ns = inc
            .namespace
            .clone()
            .unwrap_or_else(|| default_namespace.to_string());
        let key = (target_ns.clone(), inc.id.clone());
        desired_keys.insert(key.clone());

        let desired_spec = inc.to_crd_spec();
        if let Some(existing_cr) = existing_map.get(&key) {
            if !incident_spec_changed(&existing_cr.spec, &desired_spec) {
                continue;
            }
        }

        let mut labels = BTreeMap::new();
        labels.insert(
            MANAGED_BY_LABEL_KEY.to_string(),
            MANAGED_BY_LABEL_VAL.to_string(),
        );

        let cr = Incident {
            metadata: ObjectMeta {
                name: Some(inc.id.clone()),
                namespace: Some(target_ns.clone()),
                labels: Some(labels),
                ..Default::default()
            },
            spec: desired_spec,
        };

        let ns_api: Api<Incident> = Api::namespaced(client.clone(), &target_ns);
        let pp = PatchParams::apply(FIELD_MANAGER).force();
        match tokio::time::timeout(
            DEFAULT_K8S_REQUEST_TIMEOUT,
            ns_api.patch(&inc.id, &pp, &Patch::Apply(&cr)),
        )
        .await
        {
            Ok(Ok(_)) => {}
            Ok(Err(kube::Error::Api(resp)))
                if resp.code == 403 && resp.message.contains("being terminated") =>
            {
                debug!(kind = "Incident", name = %inc.id, namespace = %target_ns, "Namespace is terminating; skipping Incident apply");
            }
            Ok(Err(e)) => {
                metrics
                    .reconciliation_errors_total
                    .fetch_add(1, Ordering::Relaxed);
                warn!(audit = "cr_apply_failed", kind = "Incident", name = %inc.id, namespace = %target_ns, error = %e);
            }
            Err(_) => {
                metrics
                    .reconciliation_errors_total
                    .fetch_add(1, Ordering::Relaxed);
                warn!(audit = "cr_apply_timeout", kind = "Incident", name = %inc.id, namespace = %target_ns, "Timed out applying Incident CR");
            }
        }
    }

    if !failed_kinds.is_empty() {
        return;
    }

    for (key, _) in existing_map {
        if !desired_keys.contains(&key) {
            let (ns, name) = key;
            let ns_api: Api<Incident> = Api::namespaced(client.clone(), &ns);
            match tokio::time::timeout(
                DEFAULT_K8S_REQUEST_TIMEOUT,
                ns_api.delete(&name, &DeleteParams::default()),
            )
            .await
            {
                Ok(Ok(_)) => {
                    info!(audit = "cr_deleted", kind = "Incident", %name, namespace = %ns, "Deleted resolved Incident CR");
                }
                Ok(Err(kube::Error::Api(resp))) if resp.code == 404 => {}
                Ok(Err(e)) => {
                    metrics
                        .reconciliation_errors_total
                        .fetch_add(1, Ordering::Relaxed);
                    warn!(audit = "cr_delete_failed", kind = "Incident", %name, namespace = %ns, error = %e);
                }
                Err(_) => {
                    metrics
                        .reconciliation_errors_total
                        .fetch_add(1, Ordering::Relaxed);
                    warn!(audit = "cr_delete_timeout", kind = "Incident", %name, namespace = %ns, "Timed out deleting Incident CR");
                }
            }
        }
    }
}

async fn reconcile_monitor_status(
    client: &Client,
    mon: &SystemMonitor,
    status: &SystemMonitorStatus,
    metrics: &MetricsRegistry,
) {
    let ns = match mon.namespace() {
        Some(ns) => ns,
        None => return,
    };
    let name = mon.name_any();
    let api: Api<SystemMonitor> = Api::namespaced(client.clone(), &ns);
    let patch = json!({ "status": status });
    let pp = PatchParams::default();
    match tokio::time::timeout(
        DEFAULT_K8S_REQUEST_TIMEOUT,
        api.patch_status(&name, &pp, &Patch::Merge(&patch)),
    )
    .await
    {
        Ok(Ok(_)) => {}
        Ok(Err(err)) => {
            metrics
                .reconciliation_errors_total
                .fetch_add(1, Ordering::Relaxed);
            warn!(%name, namespace = %ns, error = %err, "Failed to update SystemMonitor status");
        }
        Err(_) => {
            metrics
                .reconciliation_errors_total
                .fetch_add(1, Ordering::Relaxed);
            warn!(%name, namespace = %ns, "Timed out updating SystemMonitor status");
        }
    }
}
