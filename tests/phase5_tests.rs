use std::{collections::BTreeMap, collections::HashMap, sync::Arc, time::Duration};

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use chrono::{Duration as ChronoDuration, Utc};
use http_body_util::BodyExt;
use k8s_openapi::api::{
    core::v1::{
        Container, ContainerState, ContainerStateTerminated, ContainerStateWaiting,
        ContainerStatus, EndpointAddress, EndpointPort, EndpointSubset, Endpoints, ObjectReference,
        Pod, PodSpec, PodStatus, Service, ServicePort, ServiceSpec,
    },
    discovery::v1::{Endpoint, EndpointConditions, EndpointSlice},
    networking::v1::{
        Ingress, IngressBackend, IngressServiceBackend, IngressSpec, ServiceBackendPort,
    },
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference, Time};
use kube::runtime::watcher::Event as WatcherEvent;
use kubeguard::{
    api::{build_router, AppState},
    collectors::{
        events::build_event_index,
        network::{collect_network, NetworkInputs},
        pods::{collect_pods, inspect_pod_issue},
    },
    crd::{
        ErrorComponent, ErrorSeverity, IncidentPhase, IncidentSpec, RemediationAction,
        RemediationPhase, RootCauseCandidate, SystemErrorSpec, SystemMonitor, SystemMonitorSpec,
    },
    lifecycle::FindingTracker,
    models::{
        compute_fingerprint, ErrorRecord, MonitorSnapshot, NodeSummary, PodSummary, PvcSummary,
    },
    rca::{analyze_snapshot, graph::build_topology_graph, timeline::build_timeline_for_findings},
    sync::{incident_spec_changed, system_error_spec_changed, track_monitor_generation},
};
use tower::ServiceExt;

fn make_error(
    id: &str,
    ns: Option<&str>,
    kind: &str,
    name: &str,
    severity: ErrorSeverity,
    component: ErrorComponent,
    symptom: &str,
) -> ErrorRecord {
    ErrorRecord {
        id: id.to_string(),
        severity,
        component,
        namespace: ns.map(ToString::to_string),
        resource_kind: kind.to_string(),
        resource_name: name.to_string(),
        timestamp: "2026-12-06T00:00:00Z".to_string(),
        symptom: symptom.to_string(),
        events: vec![],
        log_snippet: None,
        suggested_commands: vec![],
        fingerprint: Some(compute_fingerprint(&[
            kind,
            ns.unwrap_or("cluster"),
            name,
            id,
        ])),
        first_seen: None,
        last_seen: None,
        occurrences: None,
        resolved_at: None,
        status: None,
        confidence: Some(90),
        impact: None,
        evidence_refs: vec![],
        related_resources: vec![],
        recommended_actions: vec![],
        runbook_url: None,
    }
}

#[test]
fn finding_tracker_prunes_expired_resolved_entries() {
    let mut tracker = FindingTracker::new();
    let err = make_error(
        "se-pod-1",
        Some("default"),
        "Pod",
        "api-1",
        ErrorSeverity::Critical,
        ErrorComponent::Pod,
        "CrashLoopBackOff",
    );

    let active = tracker.apply(vec![err], "2026-12-06T00:00:00Z");
    assert_eq!(active.len(), 1);
    assert_eq!(tracker.tracked_len(), 1);

    let resolved = tracker.apply(vec![], "2026-12-06T00:01:00Z");
    assert!(resolved.is_empty());
    assert_eq!(tracker.tracked_len(), 1);

    let after_ttl = tracker.apply(vec![], "2026-12-06T02:00:00Z");
    assert!(after_ttl.is_empty());
    assert_eq!(tracker.tracked_len(), 0);
}

#[test]
fn sync_generation_tracking_and_spec_change_detection() {
    let mut generations = HashMap::new();
    let make_mon = |gen: Option<i64>| SystemMonitor {
        metadata: ObjectMeta {
            name: Some("cluster-default".to_string()),
            namespace: Some("kubeguard-system".to_string()),
            generation: gen,
            ..Default::default()
        },
        spec: SystemMonitorSpec::default(),
        status: None,
    };

    assert!(!track_monitor_generation(
        &mut generations,
        &WatcherEvent::Init
    ));
    assert!(!track_monitor_generation(
        &mut generations,
        &WatcherEvent::InitApply(make_mon(Some(1)))
    ));
    assert!(track_monitor_generation(
        &mut generations,
        &WatcherEvent::InitDone
    ));
    assert!(!track_monitor_generation(
        &mut generations,
        &WatcherEvent::Apply(make_mon(Some(1)))
    ));
    assert!(track_monitor_generation(
        &mut generations,
        &WatcherEvent::Apply(make_mon(Some(2)))
    ));
    assert!(track_monitor_generation(
        &mut generations,
        &WatcherEvent::Delete(make_mon(Some(2)))
    ));

    let base_err = make_error(
        "se-1",
        Some("default"),
        "Pod",
        "api",
        ErrorSeverity::Warning,
        ErrorComponent::Pod,
        "CrashLoopBackOff",
    )
    .to_crd_spec();

    let mut volatile_err = SystemErrorSpec {
        timestamp: "2026-12-06T01:00:00Z".to_string(),
        last_seen: Some("2026-12-06T01:00:00Z".to_string()),
        occurrences: Some(42),
        ..base_err.clone()
    };
    assert!(!system_error_spec_changed(&base_err, &volatile_err));

    volatile_err.symptom = "OOMKilled".to_string();
    assert!(system_error_spec_changed(&base_err, &volatile_err));

    let mut sev_changed = base_err.clone();
    sev_changed.severity = ErrorSeverity::Critical;
    assert!(system_error_spec_changed(&base_err, &sev_changed));

    let base_inc = IncidentSpec {
        title: "Pod api degraded".to_string(),
        severity: ErrorSeverity::Warning,
        namespace: Some("default".to_string()),
        phase: IncidentPhase::Open,
        root_cause_candidates: vec![RootCauseCandidate {
            rule_id: "pod-crashloop-app-error".to_string(),
            summary: "Crashing".to_string(),
            explanation: "Non-zero exit".to_string(),
            confidence: 90,
            evidence: vec!["CrashLoopBackOff".to_string()],
        }],
        confidence: 90,
        finding_refs: vec!["se-1".to_string()],
        related_resources: vec![],
        timeline_start: "2026-12-06T00:00:00Z".to_string(),
        timeline_end: "2026-12-06T00:05:00Z".to_string(),
        evidence_count: 1,
        recommended_actions: vec!["Inspect logs".to_string()],
        fingerprint: "abcd1234".to_string(),
    };

    let volatile_inc = IncidentSpec {
        timeline_start: "2026-12-06T00:01:00Z".to_string(),
        timeline_end: "2026-12-06T00:10:00Z".to_string(),
        ..base_inc.clone()
    };
    assert!(!incident_spec_changed(&base_inc, &volatile_inc));

    let mut conf_inc = base_inc.clone();
    conf_inc.confidence = 95;
    assert!(incident_spec_changed(&base_inc, &conf_inc));

    let mut title_inc = base_inc.clone();
    title_inc.title = "Different title".to_string();
    assert!(incident_spec_changed(&base_inc, &title_inc));
}

#[test]
fn network_collector_endpoint_slices_fallback_and_default_backend() {
    let mut svc = Service {
        metadata: ObjectMeta {
            name: Some("api".to_string()),
            namespace: Some("shop".to_string()),
            ..Default::default()
        },
        spec: Some(ServiceSpec {
            selector: Some(BTreeMap::from([("app".to_string(), "api".to_string())])),
            ports: Some(vec![ServicePort {
                port: 80,
                ..Default::default()
            }]),
            ..Default::default()
        }),
        ..Default::default()
    };
    svc.spec.as_mut().unwrap().type_ = Some("ClusterIP".to_string());

    let slice = EndpointSlice {
        metadata: ObjectMeta {
            name: Some("api-abc".to_string()),
            namespace: Some("shop".to_string()),
            labels: Some(BTreeMap::from([(
                "kubernetes.io/service-name".to_string(),
                "api".to_string(),
            )])),
            ..Default::default()
        },
        address_type: "IPv4".to_string(),
        endpoints: vec![
            Endpoint {
                addresses: vec!["10.0.0.1".to_string()],
                conditions: Some(EndpointConditions {
                    ready: Some(true),
                    terminating: Some(false),
                    ..Default::default()
                }),
                target_ref: Some(ObjectReference {
                    kind: Some("Pod".to_string()),
                    name: Some("api-1".to_string()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            Endpoint {
                addresses: vec!["10.0.0.2".to_string()],
                conditions: Some(EndpointConditions {
                    ready: Some(false),
                    terminating: Some(true),
                    ..Default::default()
                }),
                target_ref: Some(ObjectReference {
                    kind: Some("Pod".to_string()),
                    name: Some("api-2".to_string()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let ingress = Ingress {
        metadata: ObjectMeta {
            name: Some("gateway".to_string()),
            namespace: Some("shop".to_string()),
            ..Default::default()
        },
        spec: Some(IngressSpec {
            default_backend: Some(IngressBackend {
                service: Some(IngressServiceBackend {
                    name: "missing-svc".to_string(),
                    port: Some(ServiceBackendPort {
                        number: Some(8080),
                        ..Default::default()
                    }),
                }),
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    };

    let event_index = build_event_index(&[]);
    let mut errors = Vec::new();
    let (svcs, _health, ings) = collect_network(
        NetworkInputs {
            services: std::slice::from_ref(&svc),
            endpoint_slices: std::slice::from_ref(&slice),
            endpoints: &[],
            endpoints_ok: true,
            ingresses: std::slice::from_ref(&ingress),
            service_list_failed: false,
        },
        &["*".to_string()],
        &event_index,
        "2026-12-06T00:00:00Z",
        &mut errors,
    );

    assert_eq!(svcs.len(), 1);
    assert_eq!(svcs[0].ready_endpoints, 1);
    assert!(svcs[0].healthy);
    assert_eq!(svcs[0].target_pods, vec!["api-1".to_string()]);
    assert_eq!(ings.len(), 1);
    assert!(!ings[0].healthy);
    assert!(errors
        .iter()
        .any(|e| e.resource_kind == "Ingress" && e.severity == ErrorSeverity::Warning));

    // Legacy Endpoints fallback when endpoint_slices is empty
    let legacy_ep = Endpoints {
        metadata: ObjectMeta {
            name: Some("api".to_string()),
            namespace: Some("shop".to_string()),
            ..Default::default()
        },
        subsets: Some(vec![EndpointSubset {
            addresses: Some(vec![EndpointAddress {
                ip: "10.0.0.9".to_string(),
                target_ref: Some(ObjectReference {
                    kind: Some("Pod".to_string()),
                    name: Some("api-legacy".to_string()),
                    ..Default::default()
                }),
                ..Default::default()
            }]),
            ports: Some(vec![EndpointPort {
                port: 80,
                ..Default::default()
            }]),
            ..Default::default()
        }]),
    };

    let mut fallback_errors = Vec::new();
    let (fallback_svcs, _, _) = collect_network(
        NetworkInputs {
            services: &[svc],
            endpoint_slices: &[],
            endpoints: &[legacy_ep],
            endpoints_ok: true,
            ingresses: &[],
            service_list_failed: false,
        },
        &["*".to_string()],
        &event_index,
        "2026-12-06T00:00:00Z",
        &mut fallback_errors,
    );
    assert_eq!(fallback_svcs.len(), 1);
    assert_eq!(fallback_svcs[0].ready_endpoints, 1);
    assert!(fallback_svcs[0].healthy);
    assert_eq!(fallback_svcs[0].target_pods, vec!["api-legacy".to_string()]);
}

#[test]
fn pod_collector_grace_period_waiting_log_skip_and_controller_owner() {
    let event_index = build_event_index(&[]);

    let make_unready_pod = |age_secs: i64| Pod {
        metadata: ObjectMeta {
            name: Some("slow-pod".to_string()),
            namespace: Some("default".to_string()),
            creation_timestamp: Some(Time(Utc::now() - ChronoDuration::seconds(age_secs))),
            ..Default::default()
        },
        spec: Some(PodSpec {
            containers: vec![Container {
                name: "app".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        }),
        status: Some(PodStatus {
            phase: Some("Running".to_string()),
            container_statuses: Some(vec![ContainerStatus {
                name: "app".to_string(),
                ready: false,
                ..Default::default()
            }]),
            ..Default::default()
        }),
    };

    assert!(inspect_pod_issue(&make_unready_pod(5), &[]).is_none());
    let old_issue = inspect_pod_issue(&make_unready_pod(60), &[]).expect("past grace period");
    assert!(old_issue.1.contains("Containers not ready (0/1)"));

    let mut healthy_with_init = Pod {
        metadata: ObjectMeta {
            name: Some("ok-pod".to_string()),
            namespace: Some("app".to_string()),
            owner_references: Some(vec![
                OwnerReference {
                    kind: "ConfigMap".to_string(),
                    name: "non-controller".to_string(),
                    controller: Some(false),
                    ..Default::default()
                },
                OwnerReference {
                    kind: "ReplicaSet".to_string(),
                    name: "ok-rs".to_string(),
                    controller: Some(true),
                    ..Default::default()
                },
            ]),
            ..Default::default()
        },
        spec: Some(PodSpec {
            init_containers: Some(vec![Container {
                name: "init-ok".to_string(),
                ..Default::default()
            }]),
            containers: vec![Container {
                name: "main".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        }),
        status: Some(PodStatus {
            phase: Some("Running".to_string()),
            init_container_statuses: Some(vec![ContainerStatus {
                name: "init-ok".to_string(),
                ready: true,
                restart_count: 0,
                state: Some(ContainerState {
                    terminated: Some(ContainerStateTerminated {
                        exit_code: 0,
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            }]),
            container_statuses: Some(vec![ContainerStatus {
                name: "main".to_string(),
                ready: true,
                ..Default::default()
            }]),
            ..Default::default()
        }),
    };

    let waiting_pod = Pod {
        metadata: ObjectMeta {
            name: Some("bad-img".to_string()),
            namespace: Some("app".to_string()),
            ..Default::default()
        },
        spec: Some(PodSpec {
            containers: vec![Container {
                name: "main".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        }),
        status: Some(PodStatus {
            phase: Some("Pending".to_string()),
            container_statuses: Some(vec![ContainerStatus {
                name: "main".to_string(),
                ready: false,
                restart_count: 0,
                state: Some(ContainerState {
                    waiting: Some(ContainerStateWaiting {
                        reason: Some("ImagePullBackOff".to_string()),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            }]),
            ..Default::default()
        }),
    };

    let mut errors = Vec::new();
    let (summaries, _health, tasks) = collect_pods(
        &[healthy_with_init.clone(), waiting_pod],
        &["*".to_string()],
        true,
        &event_index,
        "2026-12-06T00:00:00Z",
        &mut errors,
    );

    assert_eq!(summaries[0].owner_kind.as_deref(), Some("ReplicaSet"));
    assert_eq!(summaries[0].owner_name.as_deref(), Some("ok-rs"));

    let ok_task = tasks
        .iter()
        .find(|t| t.pod_name == "ok-pod")
        .expect("ok-pod task");
    assert!(!ok_task
        .containers
        .iter()
        .any(|c| c.container_name == "init-ok"));
    assert!(!tasks.iter().any(|t| t.pod_name == "bad-img"));

    healthy_with_init.metadata.name = Some("ok-pod-2".to_string());
    assert!(inspect_pod_issue(&healthy_with_init, &[]).is_none());
}

#[test]
fn rca_pvc_owner_grouping_node_rules_dedup_and_topology_placeholders() {
    let mut rs_owners = HashMap::new();
    rs_owners.insert(
        ("shop".to_string(), "orders-rs".to_string()),
        "orders".to_string(),
    );

    // 1. PVC owner grouping merges Pending Pod + Pending PVC under Deployment/orders
    let mut pvc_snap = MonitorSnapshot {
        pods: vec![PodSummary {
            namespace: "shop".to_string(),
            name: "orders-rs-1".to_string(),
            phase: "Pending".to_string(),
            ready: "0/1".to_string(),
            node_name: Some("missing-node".to_string()),
            issue: Some("Pod stuck in Pending".to_string()),
            owner_kind: Some("ReplicaSet".to_string()),
            owner_name: Some("orders-rs".to_string()),
            pvc_refs: vec!["orders-data".to_string()],
            ..Default::default()
        }],
        pvcs: vec![PvcSummary {
            namespace: "shop".to_string(),
            name: "orders-data".to_string(),
            phase: "Pending".to_string(),
            healthy: false,
            ..Default::default()
        }],
        errors: vec![
            make_error(
                "se-pod",
                Some("shop"),
                "Pod",
                "orders-rs-1",
                ErrorSeverity::Warning,
                ErrorComponent::Pod,
                "Pod stuck in Pending",
            ),
            make_error(
                "se-pvc",
                Some("shop"),
                "PersistentVolumeClaim",
                "orders-data",
                ErrorSeverity::Warning,
                ErrorComponent::Storage,
                "PVC Pending",
            ),
        ],
        ..Default::default()
    };
    analyze_snapshot(&mut pvc_snap, &rs_owners);
    assert_eq!(pvc_snap.incidents.len(), 1);
    assert_eq!(pvc_snap.incidents[0].finding_refs.len(), 2);

    // 2. Node rules + eviction targets scheduled node only + candidate dedup per rule_id
    let mut node_snap = MonitorSnapshot {
        nodes: vec![
            NodeSummary {
                name: "node-good".to_string(),
                ready: true,
                ..Default::default()
            },
            NodeSummary {
                name: "node-bad".to_string(),
                ready: false,
                conditions: vec!["MemoryPressure".to_string()],
                ..Default::default()
            },
        ],
        pods: vec![
            PodSummary {
                namespace: "prod".to_string(),
                name: "worker-1".to_string(),
                phase: "Failed".to_string(),
                ready: "0/1".to_string(),
                node_name: Some("node-bad".to_string()),
                issue: Some("Pod Evicted".to_string()),
                owner_kind: Some("Job".to_string()),
                owner_name: Some("batch".to_string()),
                ..Default::default()
            },
            PodSummary {
                namespace: "prod".to_string(),
                name: "worker-2".to_string(),
                phase: "Running".to_string(),
                ready: "0/1".to_string(),
                node_name: Some("node-good".to_string()),
                issue: None,
                ..Default::default()
            },
        ],
        errors: vec![
            make_error(
                "se-node",
                None,
                "Node",
                "node-bad",
                ErrorSeverity::Critical,
                ErrorComponent::Node,
                "Node NotReady",
            ),
            make_error(
                "se-evict-1",
                Some("prod"),
                "Pod",
                "worker-1",
                ErrorSeverity::Critical,
                ErrorComponent::Pod,
                "Pod Evicted",
            ),
            make_error(
                "se-evict-2",
                Some("prod"),
                "Pod",
                "worker-1",
                ErrorSeverity::Critical,
                ErrorComponent::Pod,
                "Pod Evicted again",
            ),
        ],
        ..Default::default()
    };
    analyze_snapshot(&mut node_snap, &rs_owners);

    let node_inc = node_snap
        .incidents
        .iter()
        .find(|i| i.finding_refs.contains(&"se-node".to_string()))
        .expect("node incident");
    assert_eq!(node_inc.root_cause_candidates[0].rule_id, "node-not-ready");
    assert_eq!(node_inc.root_cause_candidates[0].confidence, 95);

    let job_inc = node_snap
        .incidents
        .iter()
        .find(|i| i.finding_refs.contains(&"se-evict-1".to_string()))
        .expect("job incident");
    let eviction_cands: Vec<_> = job_inc
        .root_cause_candidates
        .iter()
        .filter(|c| c.rule_id == "node-pressure-eviction")
        .collect();
    assert_eq!(eviction_cands.len(), 1);
    assert!(eviction_cands[0].summary.contains("node-bad"));
    assert!(!eviction_cands[0].summary.contains("node-good"));

    // 3. Topology deduplicates nodes, marks Running 0/1 unhealthy, adds Missing placeholders
    let graph = build_topology_graph(&pvc_snap, &rs_owners);
    assert!(graph
        .nodes
        .iter()
        .any(|n| n.id == "Node:missing-node" && n.status_label.as_deref() == Some("Missing")));
    let node_graph = build_topology_graph(&node_snap, &rs_owners);
    let worker2 = node_graph
        .nodes
        .iter()
        .find(|n| n.id == "Pod:prod/worker-2")
        .expect("worker-2 node");
    assert!(!worker2.healthy);

    // 4. Timeline skips bracketed container header line
    let mut log_err = make_error(
        "se-log",
        Some("prod"),
        "Pod",
        "api",
        ErrorSeverity::Warning,
        ErrorComponent::Logs,
        "Log error",
    );
    log_err.log_snippet = Some("[app --previous]\npanic: boom".to_string());
    let timeline = build_timeline_for_findings(&[&log_err]);
    let log_event = timeline
        .iter()
        .find(|e| e.kind == "Logs")
        .expect("log event");
    assert_eq!(log_event.detail, "panic: boom");
}

#[tokio::test]
async fn api_security_headers_export_search_remediation_validation_and_sse_shutdown() {
    let state = AppState::new(None, None, None);
    {
        let mut e1 = make_error(
            "se-oom",
            Some("prod"),
            "Pod",
            "api|v1",
            ErrorSeverity::Critical,
            ErrorComponent::Pod,
            "OOMKilled\nline2",
        );
        e1.first_seen = Some("2026-12-06T00:00:00Z".to_string());
        e1.occurrences = Some(3);
        e1.log_snippet = Some("before ``` fence".to_string());

        let e2 = make_error(
            "se-img",
            Some("prod"),
            "Pod",
            "web",
            ErrorSeverity::Warning,
            ErrorComponent::Pod,
            "ImagePullBackOff",
        );

        let mut snap = state.snapshot.write().await;
        *snap = Arc::new(MonitorSnapshot {
            errors: vec![e1, e2],
            ..Default::default()
        });
    }

    let app = build_router(state.clone());

    // Security headers on /healthz and cache-control on /
    let health = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health.status(), StatusCode::OK);
    assert_eq!(
        health
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .unwrap(),
        "nosniff"
    );
    assert_eq!(
        health.headers().get(header::X_FRAME_OPTIONS).unwrap(),
        "DENY"
    );
    assert_eq!(
        health.headers().get(header::REFERRER_POLICY).unwrap(),
        "same-origin"
    );

    let root = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(root.status(), StatusCode::OK);
    assert_eq!(
        root.headers().get(header::CACHE_CONTROL).unwrap(),
        "no-cache"
    );

    // Export search JSON
    let json_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/errors/export?format=json&search=OOMKilled")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(json_res.status(), StatusCode::OK);
    let json_bytes = json_res.into_body().collect().await.unwrap().to_bytes();
    let exported: Vec<ErrorRecord> = serde_json::from_slice(&json_bytes).unwrap();
    assert_eq!(exported.len(), 1);
    assert_eq!(exported[0].id, "se-oom");

    // Export Markdown escaping, fences, and metadata
    let md_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/errors/export?format=md&search=OOMKilled")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(md_res.status(), StatusCode::OK);
    let md_text = String::from_utf8(
        md_res
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(
        md_text.contains("| Severity | Component | Resource | Namespace | Occurrences | Symptom |")
    );
    assert!(md_text.contains("api\\|v1"));
    assert!(md_text.contains("OOMKilled line2"));
    assert!(md_text.contains("**First Seen:** `2026-12-06T00:00:00Z`"));
    assert!(md_text.contains("````text"));

    // Remediation input validation (400 cases)
    let invalid_payloads = [
        serde_json::json!({
            "action": RemediationAction::RestartRollout,
            "targetKind": "Deployment",
            "targetNamespace": "default",
            "targetName": "api",
            "reason": "   "
        }),
        serde_json::json!({
            "action": RemediationAction::RestartRollout,
            "targetKind": "Deployment",
            "targetNamespace": "bad,ns",
            "targetName": "api",
            "reason": "restart"
        }),
        serde_json::json!({
            "action": RemediationAction::ScaleWorkload,
            "targetKind": "Deployment",
            "targetNamespace": "default",
            "targetName": "api",
            "reason": "scale"
        }),
        serde_json::json!({
            "action": RemediationAction::ScaleWorkload,
            "targetKind": "Deployment",
            "targetNamespace": "default",
            "targetName": "api",
            "replicas": 101,
            "reason": "scale"
        }),
    ];
    for payload in invalid_payloads {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/remediations")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_string(&payload).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    // Create remediation and test approve validation, rejection, and 409 conflict
    let create_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/remediations")
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::to_string(&serde_json::json!({
                        "action": RemediationAction::RestartRollout,
                        "targetKind": "Deployment",
                        "targetNamespace": "default",
                        "targetName": "api",
                        "reason": "rollout stuck"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_res.status(), StatusCode::CREATED);
    let created: serde_json::Value =
        serde_json::from_slice(&create_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    let rem_id = created["id"].as_str().unwrap();

    let blank_approver = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/remediations/{rem_id}/approve"))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"approve":false,"approvedBy":"  "}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(blank_approver.status(), StatusCode::BAD_REQUEST);

    let reject_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/remediations/{rem_id}/approve"))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"approve":false,"approvedBy":"oncall"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reject_res.status(), StatusCode::OK);
    let rejected: serde_json::Value =
        serde_json::from_slice(&reject_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(
        rejected["phase"],
        serde_json::to_value(RemediationPhase::Rejected).unwrap()
    );

    let repeat_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/remediations/{rem_id}/approve"))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"approve":false,"approvedBy":"oncall"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(repeat_res.status(), StatusCode::CONFLICT);

    // SSE stream yields initial snapshot and terminates on shutdown_tx
    let sse_res = app
        .oneshot(
            Request::builder()
                .uri("/api/events/stream")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sse_res.status(), StatusCode::OK);

    let mut body = sse_res.into_body();
    let first_frame = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .expect("initial SSE frame timeout")
        .expect("SSE stream ended prematurely")
        .expect("SSE frame error");
    let frame_bytes = first_frame.into_data().unwrap_or_default();
    let frame_text = String::from_utf8_lossy(&frame_bytes);
    assert!(frame_text.contains("event: snapshot"));

    let _ = state.shutdown_tx.send(true);
    let end_res = tokio::time::timeout(Duration::from_secs(2), async {
        while body.frame().await.is_some() {}
    })
    .await;
    assert!(end_res.is_ok(), "SSE stream did not close on shutdown");
}
