pub mod events;
pub mod hygiene;
pub mod logs;
pub mod network;
pub mod nodes;
pub mod pods;
pub mod storage;
pub mod workloads;

pub use crate::collectors::logs::extract_matching_log_lines;
pub use crate::collectors::pods::inspect_pod_issue;
pub use crate::validation::compile_log_patterns;

use std::{
    collections::{HashMap, HashSet},
    sync::atomic::Ordering,
    time::Instant,
};

use chrono::Utc;
use k8s_openapi::api::{
    apps::v1::{DaemonSet, Deployment, ReplicaSet, StatefulSet},
    batch::v1::Job,
    core::v1::{ConfigMap, Endpoints, Event, Node, PersistentVolumeClaim, Pod, Service},
    discovery::v1::EndpointSlice,
    networking::v1::Ingress,
};
use kube::{api::ListParams, Api, Client};
use tracing::warn;

use crate::{
    collectors::{
        events::build_event_index,
        hygiene::{collect_ha_hygiene, collect_hygiene, HygieneInputs},
        logs::execute_log_tasks,
        network::{collect_network, probe_ingress_backends, NetworkInputs},
        nodes::{collect_nodes, fetch_node_metrics},
        pods::{collect_pods, fetch_pod_metrics},
        storage::collect_storage,
        workloads::{collect_workloads, index_replicaset_owners, WorkloadInputs},
    },
    crd::{ErrorSeverity, ErrorSummaryCount, SystemMonitorSpec, SystemMonitorStatus},
    k8s::{retry_k8s, DEFAULT_K8S_REQUEST_TIMEOUT, DEFAULT_K8S_RETRIES},
    metrics::MetricsRegistry,
    models::{ErrorRecord, KindCollectionStatus, MonitorSnapshot},
    validation::normalize_monitor_spec,
};

pub fn namespace_selected(ns: &str, configured: &[String]) -> bool {
    if configured.is_empty() || configured.iter().any(|item| item == "*") {
        return true;
    }
    configured.iter().any(|item| item == ns)
}

async fn fetch_list<K>(
    client: &Client,
    kind: &str,
    metrics: &MetricsRegistry,
) -> Result<Vec<K>, String>
where
    K: kube::Resource<DynamicType = ()> + Clone + std::fmt::Debug + serde::de::DeserializeOwned,
{
    let api: Api<K> = Api::all(client.clone());
    metrics
        .k8s_api_requests_total
        .fetch_add(1, Ordering::Relaxed);
    let lp = ListParams::default();
    match retry_k8s(
        kind,
        DEFAULT_K8S_REQUEST_TIMEOUT,
        DEFAULT_K8S_RETRIES,
        || api.list(&lp),
    )
    .await
    {
        Ok(list) => {
            metrics.set_kind_status(kind, true);
            Ok(list.items)
        }
        Err(err) => {
            metrics.k8s_api_errors_total.fetch_add(1, Ordering::Relaxed);
            metrics.set_kind_status(kind, false);
            Err(err.to_string())
        }
    }
}

pub struct CollectionOutcome {
    pub snapshot: MonitorSnapshot,
    pub failed_kinds: HashSet<String>,
    pub replicaset_owners: HashMap<(String, String), String>,
}

/// Collect cluster health and active errors across Control Plane, Nodes, Workloads/Pods,
/// Network, Storage, Events, and App Logs.
pub async fn collect_snapshot(client: &Client, spec: &SystemMonitorSpec) -> MonitorSnapshot {
    let metrics = MetricsRegistry::new();
    collect_snapshot_with_status(client, spec, &metrics)
        .await
        .snapshot
}

/// Collect cluster health and active errors, reporting failed resource kinds so reconciliation
/// preserves existing CRs on partial API failures.
pub async fn collect_snapshot_with_status(
    client: &Client,
    raw_spec: &SystemMonitorSpec,
    metrics: &MetricsRegistry,
) -> CollectionOutcome {
    let started = Instant::now();
    let spec = normalize_monitor_spec(raw_spec);
    let now = Utc::now().to_rfc3339();
    let patterns = compile_log_patterns(&spec.log_config.patterns);
    let mut failed_kinds: HashSet<String> = HashSet::new();
    let mut collection_health: Vec<KindCollectionStatus> = Vec::new();

    let (
        events_res,
        (node_metrics, metrics_available),
        pod_metrics,
        nodes_res,
        pods_res,
        deployments_res,
        replicasets_res,
        statefulsets_res,
        daemonsets_res,
        jobs_res,
        services_res,
        endpoint_slices_res,
        ingresses_res,
        pvcs_res,
        configmaps_res,
    ) = tokio::join!(
        fetch_list::<Event>(client, "Event", metrics),
        fetch_node_metrics(client, metrics),
        fetch_pod_metrics(client, metrics),
        fetch_list::<Node>(client, "Node", metrics),
        fetch_list::<Pod>(client, "Pod", metrics),
        fetch_list::<Deployment>(client, "Deployment", metrics),
        fetch_list::<ReplicaSet>(client, "ReplicaSet", metrics),
        fetch_list::<StatefulSet>(client, "StatefulSet", metrics),
        fetch_list::<DaemonSet>(client, "DaemonSet", metrics),
        fetch_list::<Job>(client, "Job", metrics),
        fetch_list::<Service>(client, "Service", metrics),
        fetch_list::<EndpointSlice>(client, "EndpointSlice", metrics),
        fetch_list::<Ingress>(client, "Ingress", metrics),
        fetch_list::<PersistentVolumeClaim>(client, "PersistentVolumeClaim", metrics),
        fetch_list::<ConfigMap>(client, "ConfigMap", metrics),
    );

    let events_list = unwrap_or_record(
        "Event",
        events_res,
        &mut failed_kinds,
        &mut collection_health,
    );
    let event_index = build_event_index(&events_list);

    let nodes = unwrap_or_record("Node", nodes_res, &mut failed_kinds, &mut collection_health);
    let all_pods = unwrap_or_record("Pod", pods_res, &mut failed_kinds, &mut collection_health);
    let deployments = unwrap_or_record(
        "Deployment",
        deployments_res,
        &mut failed_kinds,
        &mut collection_health,
    );
    let replicasets = unwrap_or_record(
        "ReplicaSet",
        replicasets_res,
        &mut failed_kinds,
        &mut collection_health,
    );
    let statefulsets = unwrap_or_record(
        "StatefulSet",
        statefulsets_res,
        &mut failed_kinds,
        &mut collection_health,
    );
    let daemonsets = unwrap_or_record(
        "DaemonSet",
        daemonsets_res,
        &mut failed_kinds,
        &mut collection_health,
    );
    let jobs = unwrap_or_record("Job", jobs_res, &mut failed_kinds, &mut collection_health);
    let services = unwrap_or_record(
        "Service",
        services_res,
        &mut failed_kinds,
        &mut collection_health,
    );
    let (endpoint_slices, endpoints, endpoints_ok) = match endpoint_slices_res {
        Ok(slices) => {
            collection_health.push(KindCollectionStatus {
                kind: "EndpointSlice".to_string(),
                ok: true,
                count: slices.len(),
                error: None,
            });
            (slices, Vec::new(), true)
        }
        Err(slice_err) => match fetch_list::<Endpoints>(client, "Endpoints", metrics).await {
            Ok(eps) => {
                collection_health.push(KindCollectionStatus {
                    kind: "Endpoints".to_string(),
                    ok: true,
                    count: eps.len(),
                    error: None,
                });
                (Vec::new(), eps, true)
            }
            Err(_) => {
                warn!(kind = "EndpointSlice", error = %slice_err, "Failed to list EndpointSlice/Endpoints; preserving existing Service CRs");
                failed_kinds.insert("EndpointSlice".to_string());
                failed_kinds.insert("Service".to_string());
                collection_health.push(KindCollectionStatus {
                    kind: "EndpointSlice".to_string(),
                    ok: false,
                    count: 0,
                    error: Some(slice_err),
                });
                (Vec::new(), Vec::new(), false)
            }
        },
    };
    if failed_kinds.contains("Service") {
        failed_kinds.insert("Ingress".to_string());
    }
    let ingresses = unwrap_or_record(
        "Ingress",
        ingresses_res,
        &mut failed_kinds,
        &mut collection_health,
    );
    let pvcs = unwrap_or_record(
        "PersistentVolumeClaim",
        pvcs_res,
        &mut failed_kinds,
        &mut collection_health,
    );
    let configmaps = match configmaps_res {
        Ok(items) => {
            collection_health.push(KindCollectionStatus {
                kind: "ConfigMap".to_string(),
                ok: true,
                count: items.len(),
                error: None,
            });
            items
        }
        Err(err) => {
            collection_health.push(KindCollectionStatus {
                kind: "ConfigMap".to_string(),
                ok: false,
                count: 0,
                error: Some(err),
            });
            Vec::new()
        }
    };

    let mut errors: Vec<ErrorRecord> = Vec::new();

    let (node_summaries, nodes_health) =
        collect_nodes(&nodes, &node_metrics, &event_index, &now, &mut errors);

    let (mut pod_summaries, pods_health, log_tasks) = collect_pods(
        &all_pods,
        &spec.namespaces,
        !patterns.is_empty(),
        &event_index,
        &now,
        &mut errors,
    );
    for pod in &mut pod_summaries {
        if let Some((cpu, mem)) = pod_metrics.get(&(pod.namespace.clone(), pod.name.clone())) {
            pod.cpu_usage = cpu.clone();
            pod.memory_usage = mem.clone();
        }
    }

    execute_log_tasks(
        client,
        log_tasks,
        &spec.log_config,
        &patterns,
        &now,
        &mut errors,
        metrics,
    )
    .await;

    let replicaset_owners = index_replicaset_owners(&replicasets);
    let workload_summaries = collect_workloads(
        WorkloadInputs {
            deployments: &deployments,
            statefulsets: &statefulsets,
            daemonsets: &daemonsets,
            jobs: &jobs,
        },
        &spec.namespaces,
        &event_index,
        &now,
        &mut errors,
    );

    let (service_summaries, services_health, mut ingress_summaries) = collect_network(
        NetworkInputs {
            services: &services,
            endpoint_slices: &endpoint_slices,
            endpoints: &endpoints,
            endpoints_ok,
            ingresses: &ingresses,
            service_list_failed: failed_kinds.contains("Service"),
        },
        &spec.namespaces,
        &event_index,
        &now,
        &mut errors,
    );
    probe_ingress_backends(&mut ingress_summaries, &services).await;

    let (pvc_summaries, pvcs_health) =
        collect_storage(&pvcs, &spec.namespaces, &event_index, &now, &mut errors);

    let mut hygiene = collect_hygiene(
        HygieneInputs {
            pods: &all_pods,
            pvcs: &pvcs,
            services: &services,
            configmaps: &configmaps,
            jobs: &jobs,
        },
        &spec.namespaces,
    );
    hygiene.extend(collect_ha_hygiene(
        &workload_summaries,
        &pod_summaries,
        &ingress_summaries,
        &node_summaries,
        &replicaset_owners,
        &spec.namespaces,
    ));

    let critical_count = errors
        .iter()
        .filter(|e| e.severity == ErrorSeverity::Critical)
        .count() as i32;
    let warning_count = errors
        .iter()
        .filter(|e| e.severity == ErrorSeverity::Warning)
        .count() as i32;

    let stale = !failed_kinds.is_empty();
    let elapsed_ms = started.elapsed().as_millis() as u64;
    metrics
        .last_scan_duration_ms
        .store(elapsed_ms, Ordering::Relaxed);
    metrics.scan_count.fetch_add(1, Ordering::Relaxed);
    metrics.snapshot_stale.store(stale, Ordering::Relaxed);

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
        active_incidents: None,
        stale_snapshot: Some(stale),
        last_updated: Some(now),
    };

    CollectionOutcome {
        snapshot: MonitorSnapshot {
            status,
            errors,
            incidents: Vec::new(),
            topology: Default::default(),
            timeline: Vec::new(),
            nodes: node_summaries,
            pods: pod_summaries,
            workloads: workload_summaries,
            services: service_summaries,
            ingresses: ingress_summaries,
            pvcs: pvc_summaries,
            hygiene,
            health_score: 100,
            active_monitor: None,
            collection_health,
            stale,
            metrics_available,
        },
        failed_kinds,
        replicaset_owners,
    }
}

fn unwrap_or_record<T>(
    kind: &str,
    res: Result<Vec<T>, String>,
    failed_kinds: &mut HashSet<String>,
    collection_health: &mut Vec<KindCollectionStatus>,
) -> Vec<T> {
    match res {
        Ok(items) => {
            collection_health.push(KindCollectionStatus {
                kind: kind.to_string(),
                ok: true,
                count: items.len(),
                error: None,
            });
            items
        }
        Err(err) => {
            warn!(kind = kind, error = %err, "Failed to list Kubernetes resource kind; preserving existing CRs");
            failed_kinds.insert(kind.to_string());
            collection_health.push(KindCollectionStatus {
                kind: kind.to_string(),
                ok: false,
                count: 0,
                error: Some(err),
            });
            Vec::new()
        }
    }
}
