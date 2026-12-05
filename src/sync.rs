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
use tokio::sync::{broadcast, mpsc, RwLock};
use tracing::{debug, info, warn};

use crate::{
    collectors::collect_snapshot_with_status,
    crd::{Incident, SystemError, SystemMonitor, SystemMonitorSpec, SystemMonitorStatus},
    k8s::{retry_k8s, DEFAULT_K8S_REQUEST_TIMEOUT, DEFAULT_K8S_RETRIES},
    lifecycle::FindingTracker,
    metrics::MetricsRegistry,
    models::{ActiveMonitorInfo, ErrorRecord, IncidentRecord, MonitorSnapshot},
    rca::analyze_snapshot,
    validation::{normalize_monitor_spec, validate_monitor_spec},
};

const MANAGED_BY_LABEL_KEY: &str = "app.kubernetes.io/managed-by";
const MANAGED_BY_LABEL_VAL: &str = "kubeguard";
const FIELD_MANAGER: &str = "kubeguard-operator";
const LEADER_LEASE_NAME: &str = "kubeguard-leader";
const LEASE_DURATION_SECONDS: i32 = 15;
const LEASE_RENEW_INTERVAL: Duration = Duration::from_secs(5);

/// Spawn Kubernetes watchers and the periodic/event-driven reconciliation loop.
/// Returns the `mpsc::Sender<()>` so API/remediation triggers can request an immediate rescan.
pub fn spawn_monitor_loop(
    client: Client,
    default_namespace: String,
    snapshot: Arc<RwLock<Arc<MonitorSnapshot>>>,
    updates_tx: broadcast::Sender<Arc<MonitorSnapshot>>,
    metrics: MetricsRegistry,
) -> mpsc::Sender<()> {
    let (notify_tx, mut notify_rx) = mpsc::channel::<()>(16);
    let is_leader =
        spawn_leader_election(client.clone(), default_namespace.clone(), metrics.clone());

    spawn_resource_watcher::<Pod>(client.clone(), notify_tx.clone(), "Pod");
    spawn_resource_watcher::<Node>(client.clone(), notify_tx.clone(), "Node");
    spawn_resource_watcher::<Event>(client.clone(), notify_tx.clone(), "Event");
    spawn_resource_watcher::<SystemMonitor>(client.clone(), notify_tx.clone(), "SystemMonitor");

    let tx_clone = notify_tx.clone();
    tokio::spawn(async move {
        let _ = tx_clone.try_send(());
        let mut scan_interval = Duration::from_secs(30);
        let mut tracker = FindingTracker::new();

        loop {
            tokio::select! {
                _ = notify_rx.recv() => {
                    tokio::time::sleep(Duration::from_millis(750)).await;
                    while notify_rx.try_recv().is_ok() {}
                }
                _ = tokio::time::sleep(scan_interval) => {}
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

            if leader {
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
            } else {
                debug!("Standby replica: skipping CRD write reconciliation");
            }

            let shared_snapshot = Arc::new(outcome.snapshot);
            {
                let mut guard = snapshot.write().await;
                *guard = shared_snapshot.clone();
            }
            let _ = updates_tx.send(shared_snapshot);
        }
    });

    notify_tx
}

fn spawn_leader_election(
    client: Client,
    namespace: String,
    metrics: MetricsRegistry,
) -> Arc<AtomicBool> {
    let is_leader = Arc::new(AtomicBool::new(false));
    let flag = is_leader.clone();
    let holder_id = std::env::var("HOSTNAME")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("kubeguard-{}", std::process::id()));

    tokio::spawn(async move {
        let api: Api<Lease> = Api::namespaced(client, &namespace);
        loop {
            let acquired = try_acquire_or_renew_lease(&api, &namespace, &holder_id).await;
            let prev = flag.swap(acquired, Ordering::Release);
            metrics.is_leader.store(acquired, Ordering::Relaxed);
            if acquired && !prev {
                info!(audit = "leader_acquired", holder = %holder_id, namespace = %namespace, "Acquired KubeGuard leader lease");
            } else if !acquired && prev {
                warn!(audit = "leader_lost", holder = %holder_id, namespace = %namespace, "Lost KubeGuard leader lease");
            }
            tokio::time::sleep(LEASE_RENEW_INTERVAL).await;
        }
    });

    is_leader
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
            match api.create(&PostParams::default(), &lease).await {
                Ok(_) => true,
                Err(err) => {
                    debug!(error = %err, "Failed to create leader Lease");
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
                match api
                    .replace(LEADER_LEASE_NAME, &PostParams::default(), &lease)
                    .await
                {
                    Ok(_) => true,
                    Err(err) => {
                        debug!(error = %err, "Failed to renew/acquire leader Lease");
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

fn spawn_resource_watcher<K>(client: Client, notify_tx: mpsc::Sender<()>, label: &'static str)
where
    K: kube::Resource<DynamicType = ()>
        + Clone
        + std::fmt::Debug
        + serde::de::DeserializeOwned
        + Send
        + 'static,
{
    tokio::spawn(async move {
        let api: Api<K> = Api::all(client);
        let mut stream = Box::pin(watcher(api, WatcherConfig::default()));
        while let Some(event) = stream.next().await {
            match event {
                Ok(WatcherEvent::Apply(_) | WatcherEvent::Delete(_) | WatcherEvent::InitDone) => {
                    let _ = notify_tx.try_send(());
                }
                Ok(_) => {}
                Err(err) => {
                    debug!(resource = label, error = %err, "Watcher stream error (retrying)");
                    tokio::time::sleep(Duration::from_secs(5)).await;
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
        desired_keys.insert(key);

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
            spec: err.to_crd_spec(),
        };

        let ns_api: Api<SystemError> = Api::namespaced(client.clone(), &target_ns);
        let pp = PatchParams::apply(FIELD_MANAGER).force();
        if let Err(e) = ns_api.patch(&err.id, &pp, &Patch::Apply(&cr)).await {
            metrics
                .reconciliation_errors_total
                .fetch_add(1, Ordering::Relaxed);
            warn!(audit = "cr_apply_failed", kind = "SystemError", name = %err.id, namespace = %target_ns, error = %e);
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
            if let Err(e) = ns_api.delete(&name, &DeleteParams::default()).await {
                metrics
                    .reconciliation_errors_total
                    .fetch_add(1, Ordering::Relaxed);
                warn!(audit = "cr_delete_failed", kind = "SystemError", %name, namespace = %ns, error = %e);
            } else {
                info!(audit = "cr_deleted", kind = "SystemError", %name, namespace = %ns, "Deleted resolved SystemError CR");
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
        desired_keys.insert(key);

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
            spec: inc.to_crd_spec(),
        };

        let ns_api: Api<Incident> = Api::namespaced(client.clone(), &target_ns);
        let pp = PatchParams::apply(FIELD_MANAGER).force();
        if let Err(e) = ns_api.patch(&inc.id, &pp, &Patch::Apply(&cr)).await {
            metrics
                .reconciliation_errors_total
                .fetch_add(1, Ordering::Relaxed);
            warn!(audit = "cr_apply_failed", kind = "Incident", name = %inc.id, namespace = %target_ns, error = %e);
        }
    }

    if !failed_kinds.is_empty() {
        return;
    }

    for (key, _) in existing_map {
        if !desired_keys.contains(&key) {
            let (ns, name) = key;
            let ns_api: Api<Incident> = Api::namespaced(client.clone(), &ns);
            if let Err(e) = ns_api.delete(&name, &DeleteParams::default()).await {
                metrics
                    .reconciliation_errors_total
                    .fetch_add(1, Ordering::Relaxed);
                warn!(audit = "cr_delete_failed", kind = "Incident", %name, namespace = %ns, error = %e);
            } else {
                info!(audit = "cr_deleted", kind = "Incident", %name, namespace = %ns, "Deleted resolved Incident CR");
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
    if let Err(err) = api.patch_status(&name, &pp, &Patch::Merge(&patch)).await {
        metrics
            .reconciliation_errors_total
            .fetch_add(1, Ordering::Relaxed);
        warn!(%name, namespace = %ns, error = %err, "Failed to update SystemMonitor status");
    }
}
