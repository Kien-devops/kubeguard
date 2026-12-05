use std::{collections::HashMap, sync::Arc, time::Duration};

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use k8s_openapi::api::core::v1::{
    Container, ContainerState, ContainerStateWaiting, ContainerStatus,
    PersistentVolumeClaimVolumeSource, Pod, PodSpec, PodStatus, Volume,
};
use kube::CustomResourceExt;
use kubeguard::{
    api::{build_router, AppState},
    collectors::{events::build_event_index, pods::collect_pods},
    crd::{
        ErrorComponent, ErrorSeverity, FindingStatus, Incident, LogConfig, RemediationAction,
        RemediationRun, SystemMonitorSpec,
    },
    k8s::{is_transient_kube_error, retry_k8s},
    lifecycle::FindingTracker,
    models::{
        compute_fingerprint, ErrorRecord, MonitorSnapshot, NodeSummary, PodSummary, PvcSummary,
        ServiceSummary, WorkloadSummary,
    },
    rca::analyze_snapshot,
    validation::{normalize_monitor_spec, validate_monitor_spec},
};
use tower::ServiceExt;

fn make_sample_error(id: &str, ns: &str, kind: &str, name: &str, symptom: &str) -> ErrorRecord {
    ErrorRecord {
        id: id.to_string(),
        severity: ErrorSeverity::Critical,
        component: ErrorComponent::Pod,
        namespace: Some(ns.to_string()),
        resource_kind: kind.to_string(),
        resource_name: name.to_string(),
        timestamp: "2026-12-06T00:00:00Z".to_string(),
        symptom: symptom.to_string(),
        events: vec![],
        log_snippet: None,
        suggested_commands: vec![format!("kubectl describe {kind} {name} -n {ns}")],
        fingerprint: Some(compute_fingerprint(&[kind, ns, name, "status"])),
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
fn crd_schemas_include_incident_and_remediation_run() {
    let inc = Incident::crd();
    assert_eq!(inc.metadata.name.as_deref(), Some("incidents.kubeguard.io"));

    let rem = RemediationRun::crd();
    assert_eq!(
        rem.metadata.name.as_deref(),
        Some("remediationruns.kubeguard.io")
    );
}

#[test]
fn finding_tracker_deduplicates_and_tracks_lifecycle() {
    let mut tracker = FindingTracker::new();
    let e1 = make_sample_error(
        "se-1",
        "default",
        "Pod",
        "api-1",
        "OOMKilled (Exit Code 137)",
    );
    let e2 = make_sample_error("se-1-dup", "default", "Pod", "api-1", "CrashLoopBackOff");

    let cycle1 = tracker.apply(vec![e1, e2], "2026-12-06T00:00:00Z");
    assert_eq!(cycle1.len(), 1);
    assert_eq!(cycle1[0].occurrences, Some(1));
    assert_eq!(cycle1[0].status, Some(FindingStatus::Active));
    assert_eq!(
        cycle1[0].first_seen.as_deref(),
        Some("2026-12-06T00:00:00Z")
    );

    let e3 = make_sample_error(
        "se-1",
        "default",
        "Pod",
        "api-1",
        "OOMKilled (Exit Code 137)",
    );
    let cycle2 = tracker.apply(vec![e3], "2026-12-06T00:01:00Z");
    assert_eq!(cycle2.len(), 1);
    assert_eq!(cycle2[0].occurrences, Some(2));
    assert_eq!(
        cycle2[0].first_seen.as_deref(),
        Some("2026-12-06T00:00:00Z")
    );
    assert_eq!(cycle2[0].last_seen.as_deref(), Some("2026-12-06T00:01:00Z"));

    // Resolve and reopen
    let cycle3 = tracker.apply(vec![], "2026-12-06T00:02:00Z");
    assert!(cycle3.is_empty());

    let e4 = make_sample_error(
        "se-1",
        "default",
        "Pod",
        "api-1",
        "OOMKilled (Exit Code 137)",
    );
    let cycle4 = tracker.apply(vec![e4], "2026-12-06T00:03:00Z");
    assert_eq!(cycle4[0].occurrences, Some(3));
    assert_eq!(cycle4[0].resolved_at, None);
    assert_eq!(cycle4[0].status, Some(FindingStatus::Active));
}

#[test]
fn monitor_spec_validation_and_normalization() {
    let valid = SystemMonitorSpec::default();
    assert!(validate_monitor_spec(&valid).is_ok());

    let bad_interval = SystemMonitorSpec {
        scan_interval_seconds: 1,
        ..Default::default()
    };
    assert!(validate_monitor_spec(&bad_interval).is_err());

    let bad_regex = SystemMonitorSpec {
        log_config: LogConfig {
            patterns: vec!["[unclosed".to_string()],
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(validate_monitor_spec(&bad_regex).is_err());

    let bad_ns = SystemMonitorSpec {
        namespaces: vec!["INVALID_NS!".to_string()],
        ..Default::default()
    };
    assert!(validate_monitor_spec(&bad_ns).is_err());

    let normalized = normalize_monitor_spec(&bad_interval);
    assert_eq!(normalized.scan_interval_seconds, 5);
}

#[test]
fn collect_pods_schedules_all_containers_and_init_containers() {
    let mut pod = Pod::default();
    pod.metadata.name = Some("multi-pod".to_string());
    pod.metadata.namespace = Some("app".to_string());
    pod.spec = Some(PodSpec {
        init_containers: Some(vec![Container {
            name: "init-migrations".to_string(),
            ..Default::default()
        }]),
        containers: vec![
            Container {
                name: "web".to_string(),
                ..Default::default()
            },
            Container {
                name: "sidecar".to_string(),
                ..Default::default()
            },
        ],
        volumes: Some(vec![Volume {
            name: "data".to_string(),
            persistent_volume_claim: Some(PersistentVolumeClaimVolumeSource {
                claim_name: "app-pvc".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        }]),
        ..Default::default()
    });
    pod.status = Some(PodStatus {
        phase: Some("Running".to_string()),
        init_container_statuses: Some(vec![ContainerStatus {
            name: "init-migrations".to_string(),
            ready: true,
            ..Default::default()
        }]),
        container_statuses: Some(vec![
            ContainerStatus {
                name: "web".to_string(),
                ready: true,
                restart_count: 1,
                ..Default::default()
            },
            ContainerStatus {
                name: "sidecar".to_string(),
                ready: false,
                state: Some(ContainerState {
                    waiting: Some(ContainerStateWaiting {
                        reason: Some("CrashLoopBackOff".to_string()),
                        message: Some("back-off".to_string()),
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            },
        ]),
        ..Default::default()
    });

    let event_index = build_event_index(&[]);
    let mut errors = Vec::new();
    let (summaries, health, tasks) = collect_pods(
        &[pod],
        &["*".to_string()],
        true,
        &event_index,
        "2026-12-06T00:00:00Z",
        &mut errors,
    );

    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].pvc_refs, vec!["app-pvc".to_string()]);
    assert_eq!(health.unhealthy, 1);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].containers.len(), 3);
    assert!(tasks[0]
        .containers
        .iter()
        .any(|c| c.container_name == "init-migrations" && c.is_init));
    assert!(tasks[0]
        .containers
        .iter()
        .any(|c| c.container_name == "web" && c.has_restarts));
    assert!(tasks[0]
        .containers
        .iter()
        .any(|c| c.container_name == "sidecar"));
}

#[test]
fn rca_engine_correlates_pvc_pending_and_builds_topology() {
    let mut snap = MonitorSnapshot {
        nodes: vec![NodeSummary {
            name: "node-1".to_string(),
            ready: true,
            ..Default::default()
        }],
        workloads: vec![WorkloadSummary {
            kind: "Deployment".to_string(),
            namespace: "shop".to_string(),
            name: "orders".to_string(),
            desired: 1,
            ready: 0,
            healthy: false,
            issue: Some("Deployment ready replicas 0/1".to_string()),
        }],
        pods: vec![PodSummary {
            namespace: "shop".to_string(),
            name: "orders-abc-123".to_string(),
            phase: "Pending".to_string(),
            ready: "0/1".to_string(),
            restarts: 0,
            node_name: Some("node-1".to_string()),
            issue: Some("Pod stuck in Pending".to_string()),
            owner_kind: Some("ReplicaSet".to_string()),
            owner_name: Some("orders-abc".to_string()),
            pvc_refs: vec!["orders-data".to_string()],
            secret_refs: vec!["db-creds".to_string()],
            ..Default::default()
        }],
        pvcs: vec![PvcSummary {
            namespace: "shop".to_string(),
            name: "orders-data".to_string(),
            phase: "Pending".to_string(),
            healthy: false,
            ..Default::default()
        }],
        services: vec![ServiceSummary {
            namespace: "shop".to_string(),
            name: "orders-svc".to_string(),
            healthy: false,
            ready_endpoints: 0,
            ..Default::default()
        }],
        errors: vec![
            make_sample_error(
                "se-pod",
                "shop",
                "Pod",
                "orders-abc-123",
                "Pod stuck in Pending",
            ),
            make_sample_error(
                "se-dep",
                "shop",
                "Deployment",
                "orders",
                "Deployment ready replicas 0/1",
            ),
        ],
        ..Default::default()
    };

    let mut rs_owners = HashMap::new();
    rs_owners.insert(
        ("shop".to_string(), "orders-abc".to_string()),
        "orders".to_string(),
    );

    analyze_snapshot(&mut snap, &rs_owners);

    assert_eq!(snap.incidents.len(), 1);
    assert!(snap.incidents[0]
        .root_cause_candidates
        .iter()
        .any(|c| c.rule_id == "pod-pending-pvc"));
    assert!(snap
        .topology
        .edges
        .iter()
        .any(|e| e.relation == "manages" && e.from == "Deployment:shop/orders"));
    assert!(snap
        .topology
        .nodes
        .iter()
        .any(|n| n.kind == "Secret" && n.status_label.as_deref() == Some("metadata-only")));
}

#[tokio::test]
async fn api_export_pagination_metrics_and_remediation_policy() {
    let state = AppState::new(None, None, None);
    {
        let mut snap = state.snapshot.write().await;
        *snap = Arc::new(MonitorSnapshot {
            errors: vec![
                make_sample_error("se-1", "ns1", "Pod", "pod-1", "CrashLoopBackOff"),
                make_sample_error("se-2", "ns2", "Pod", "pod-2", "OOMKilled"),
            ],
            ..Default::default()
        });
    }
    let app = build_router(state);

    // Unsupported export format returns 400
    let bad_export = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/errors/export?format=xml")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_export.status(), StatusCode::BAD_REQUEST);

    // Pagination slice + X-Total-Count
    let paged = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/errors?offset=1&limit=1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(paged.status(), StatusCode::OK);
    assert_eq!(paged.headers().get("X-Total-Count").unwrap(), "2");
    let body = paged.into_body().collect().await.unwrap().to_bytes();
    let list: Vec<ErrorRecord> = serde_json::from_slice(&body).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, "se-2");

    // Prometheus metrics endpoint
    let metrics_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/metrics")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(metrics_res.status(), StatusCode::OK);
    let metrics_text = String::from_utf8(
        metrics_res
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(metrics_text.contains("kubeguard_scan_duration_seconds"));

    // RemediationRun disabled by default
    let create_rem = app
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
                        "reason": "test"
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_rem.status(), StatusCode::CREATED);
    let rem_json: serde_json::Value =
        serde_json::from_slice(&create_rem.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    let rem_id = rem_json["id"].as_str().unwrap();

    let approve_rem = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/remediations/{rem_id}/approve"))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"approve":true,"approvedBy":"tester"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(approve_rem.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn retry_k8s_times_out_and_classifies_transient_errors() {
    let err = kube::Error::Api(kube::error::ErrorResponse {
        status: "Failure".to_string(),
        message: "TooManyRequests".to_string(),
        reason: "TooManyRequests".to_string(),
        code: 429,
    });
    assert!(is_transient_kube_error(&err));

    let res: Result<(), _> = retry_k8s("slow_op", Duration::from_millis(20), 0, || async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        Ok(())
    })
    .await;
    assert!(res.is_err());
}
