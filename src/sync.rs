use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use futures::StreamExt;
use k8s_openapi::api::core::v1::{Event, Node, Pod};
use kube::{
    api::{DeleteParams, ListParams, ObjectMeta, Patch, PatchParams},
    runtime::watcher::{watcher, Config as WatcherConfig},
    Api, Client, ResourceExt,
};
use serde_json::json;
use tokio::sync::{broadcast, mpsc, RwLock};
use tracing::{debug, info, warn};

use crate::{
    collector::collect_snapshot,
    crd::{SystemError, SystemMonitor, SystemMonitorSpec, SystemMonitorStatus},
    models::{ErrorRecord, MonitorSnapshot},
};

const MANAGED_BY_LABEL_KEY: &str = "app.kubernetes.io/managed-by";
const MANAGED_BY_LABEL_VAL: &str = "kubeguard";
const FIELD_MANAGER: &str = "kubeguard-operator";

/// Spawn Kubernetes watchers and the periodic/event-driven reconciliation loop.
pub fn spawn_monitor_loop(
    client: Client,
    default_namespace: String,
    snapshot: Arc<RwLock<MonitorSnapshot>>,
    updates_tx: broadcast::Sender<MonitorSnapshot>,
) {
    let (notify_tx, mut notify_rx) = mpsc::channel::<()>(16);

    // Watch Pods, Nodes, Events, and SystemMonitors to trigger near-realtime reconciliation
    spawn_resource_watcher::<Pod>(client.clone(), notify_tx.clone(), "Pod");
    spawn_resource_watcher::<Node>(client.clone(), notify_tx.clone(), "Node");
    spawn_resource_watcher::<Event>(client.clone(), notify_tx.clone(), "Event");
    spawn_resource_watcher::<SystemMonitor>(client.clone(), notify_tx.clone(), "SystemMonitor");

    tokio::spawn(async move {
        // Trigger initial scan immediately
        let _ = notify_tx.try_send(());
        let mut scan_interval = Duration::from_secs(30);

        loop {
            tokio::select! {
                _ = notify_rx.recv() => {
                    // Short debounce to coalesce event bursts
                    tokio::time::sleep(Duration::from_millis(750)).await;
                    while notify_rx.try_recv().is_ok() {}
                }
                _ = tokio::time::sleep(scan_interval) => {}
            }

            let (monitors, active_spec) = load_active_monitor_spec(&client).await;
            scan_interval = Duration::from_secs(active_spec.scan_interval_seconds.max(5) as u64);

            let new_snapshot = collect_snapshot(&client, &active_spec).await;

            // Sync CRs (best-effort if CRDs are not installed yet)
            reconcile_system_errors(&client, &default_namespace, &new_snapshot.errors).await;
            reconcile_monitor_statuses(&client, &monitors, &new_snapshot.status).await;

            {
                let mut guard = snapshot.write().await;
                *guard = new_snapshot.clone();
            }
            let _ = updates_tx.send(new_snapshot);
        }
    });
}

fn spawn_resource_watcher<K>(
    client: Client,
    notify_tx: mpsc::Sender<()>,
    label: &'static str,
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
        let mut stream = Box::pin(watcher(api, WatcherConfig::default()));
        while let Some(event) = stream.next().await {
            match event {
                Ok(_) => {
                    let _ = notify_tx.try_send(());
                }
                Err(err) => {
                    debug!(resource = label, error = %err, "Watcher stream error (retrying)");
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            }
        }
    });
}

async fn load_active_monitor_spec(client: &Client) -> (Vec<SystemMonitor>, SystemMonitorSpec) {
    let api: Api<SystemMonitor> = Api::all(client.clone());
    match api.list(&ListParams::default()).await {
        Ok(list) => {
            let monitors = list.items;
            let spec = monitors
                .first()
                .map(|m| m.spec.clone())
                .unwrap_or_default();
            (monitors, spec)
        }
        Err(err) => {
            debug!(error = %err, "Could not list SystemMonitor CRs; using default spec");
            (Vec::new(), SystemMonitorSpec::default())
        }
    }
}

async fn reconcile_system_errors(
    client: &Client,
    default_namespace: &str,
    errors: &[ErrorRecord],
) {
    let all_api: Api<SystemError> = Api::all(client.clone());
    let lp = ListParams::default().labels(&format!("{MANAGED_BY_LABEL_KEY}={MANAGED_BY_LABEL_VAL}"));

    let existing = match all_api.list(&lp).await {
        Ok(list) => list.items,
        Err(err) => {
            debug!(error = %err, "SystemError CRD not available or unreadable; skipping CR sync");
            return;
        }
    };

    let mut existing_map: HashMap<(String, String), SystemError> = HashMap::new();
    for item in existing {
        let ns = item.namespace().unwrap_or_else(|| default_namespace.to_string());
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
            warn!(name = %err.id, namespace = %target_ns, error = %e, "Failed to apply SystemError CR");
        }
    }

    for (key, _) in existing_map {
        if !desired_keys.contains(&key) {
            let (ns, name) = key;
            let ns_api: Api<SystemError> = Api::namespaced(client.clone(), &ns);
            if let Err(e) = ns_api.delete(&name, &DeleteParams::default()).await {
                warn!(%name, namespace = %ns, error = %e, "Failed to delete resolved SystemError CR");
            } else {
                info!(%name, namespace = %ns, "Deleted resolved SystemError CR");
            }
        }
    }
}

async fn reconcile_monitor_statuses(
    client: &Client,
    monitors: &[SystemMonitor],
    status: &SystemMonitorStatus,
) {
    for mon in monitors {
        let ns = match mon.namespace() {
            Some(ns) => ns,
            None => continue,
        };
        let name = mon.name_any();
        let api: Api<SystemMonitor> = Api::namespaced(client.clone(), &ns);
        let patch = json!({ "status": status });
        let pp = PatchParams::apply(FIELD_MANAGER);
        if let Err(err) = api.patch_status(&name, &pp, &Patch::Merge(&patch)).await {
            warn!(%name, namespace = %ns, error = %err, "Failed to update SystemMonitor status");
        }
    }
}
