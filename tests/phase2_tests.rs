use std::sync::Arc;

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use http_body_util::BodyExt;
use k8s_openapi::api::core::v1::{
    ContainerState, ContainerStateWaiting, ContainerStatus, Pod, PodStatus,
};
use kubeguard::{
    collector::{compile_log_patterns, extract_matching_log_lines, inspect_pod_issue},
    crd::{default_log_patterns, ErrorComponent, ErrorEvent, ErrorSeverity},
    export::render_markdown_report,
    models::{make_error_id, ErrorRecord, MonitorSnapshot},
    server::{build_router, AppState},
};
use tower::ServiceExt;

fn sample_errors() -> Vec<ErrorRecord> {
    vec![
        ErrorRecord {
            id: make_error_id("pod", Some("payments"), "checkout-api-7f9b", "status"),
            severity: ErrorSeverity::Critical,
            component: ErrorComponent::Pod,
            namespace: Some("payments".to_string()),
            resource_kind: "Pod".to_string(),
            resource_name: "checkout-api-7f9b".to_string(),
            timestamp: "2026-12-03T10:30:00Z".to_string(),
            symptom: "OOMKilled (Exit Code 137)".to_string(),
            events: vec![ErrorEvent {
                event_type: Some("Warning".to_string()),
                reason: "BackOff".to_string(),
                message: "Back-off restarting failed container".to_string(),
                count: Some(4),
                last_seen: Some("2026-12-03T10:29:50Z".to_string()),
            }],
            log_snippet: Some("[--previous]\nfatal error: runtime: Out of memory".to_string()),
            suggested_commands: vec![
                "kubectl describe pod checkout-api-7f9b -n payments".to_string(),
                "kubectl logs checkout-api-7f9b -n payments --previous --tail=100".to_string(),
            ],
            fingerprint: None,
            first_seen: None,
            last_seen: None,
            occurrences: None,
            resolved_at: None,
            status: None,
            confidence: None,
            impact: None,
            evidence_refs: vec![],
            related_resources: vec![],
            recommended_actions: vec![],
            runbook_url: None,
        },
        ErrorRecord {
            id: make_error_id("svc", Some("default"), "web-frontend", "no-endpoints"),
            severity: ErrorSeverity::Warning,
            component: ErrorComponent::Network,
            namespace: Some("default".to_string()),
            resource_kind: "Service".to_string(),
            resource_name: "web-frontend".to_string(),
            timestamp: "2026-12-03T10:30:00Z".to_string(),
            symptom: "Service has 0 Ready Endpoints".to_string(),
            events: vec![],
            log_snippet: None,
            suggested_commands: vec!["kubectl describe svc web-frontend -n default".to_string()],
            fingerprint: None,
            first_seen: None,
            last_seen: None,
            occurrences: None,
            resolved_at: None,
            status: None,
            confidence: None,
            impact: None,
            evidence_refs: vec![],
            related_resources: vec![],
            recommended_actions: vec![],
            runbook_url: None,
        },
    ]
}

#[test]
fn error_id_is_dns1123_and_bounded() {
    let id = make_error_id(
        "Pod",
        Some("very-long-namespace-name-for-testing"),
        "extremely-long-pod-name-with-hash-1234567890-abcde",
        "crash",
    );
    assert!(id.len() <= 63);
    assert!(id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
    assert!(!id.starts_with('-') && !id.ends_with('-'));
}

#[test]
fn log_extractor_matches_default_patterns() {
    let patterns = compile_log_patterns(&default_log_patterns());
    let logs = "\
2026-12-03T10:00:00Z INFO starting server
2026-12-03T10:00:01Z ERROR ECONNREFUSED 10.96.0.10:5432
2026-12-03T10:00:02Z INFO healthcheck ok
2026-12-03T10:00:03Z panic: nil pointer dereference
";
    let snippet = extract_matching_log_lines(logs, &patterns, 10).expect("should match");
    assert!(snippet.contains("ECONNREFUSED"));
    assert!(snippet.contains("panic: nil pointer dereference"));
    assert!(!snippet.contains("healthcheck ok"));
}

#[test]
fn markdown_export_includes_summary_events_logs_and_commands() {
    let md = render_markdown_report(&sample_errors());
    assert!(md.contains("# KubeGuard System Error Report"));
    assert!(md.contains("checkout-api-7f9b"));
    assert!(md.contains("OOMKilled (Exit Code 137)"));
    assert!(md.contains("kubectl logs checkout-api-7f9b -n payments --previous --tail=100"));
}

#[tokio::test]
async fn api_errors_filtering_and_export_endpoints() {
    let state = AppState::new(None, None, None);
    {
        let mut snap = state.snapshot.write().await;
        *snap = Arc::new(MonitorSnapshot {
            errors: sample_errors(),
            ..Default::default()
        });
    }

    let app = build_router(state);

    // Filter by namespace
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/errors?namespace=payments")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let list: Vec<ErrorRecord> = serde_json::from_slice(&body).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].resource_name, "checkout-api-7f9b");

    // Export Markdown
    let md_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/errors/export?format=md")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(md_res.status(), StatusCode::OK);
    assert_eq!(
        md_res.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/markdown; charset=utf-8"
    );
    let md_bytes = md_res.into_body().collect().await.unwrap().to_bytes();
    let md_text = String::from_utf8(md_bytes.to_vec()).unwrap();
    assert!(md_text.contains("# KubeGuard System Error Report"));

    // Export JSON
    let json_res = app
        .oneshot(
            Request::builder()
                .uri("/api/errors/export?format=json&severity=Critical")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(json_res.status(), StatusCode::OK);
    let json_bytes = json_res.into_body().collect().await.unwrap().to_bytes();
    let exported: Vec<ErrorRecord> = serde_json::from_slice(&json_bytes).unwrap();
    assert_eq!(exported.len(), 1);
    assert_eq!(exported[0].severity, ErrorSeverity::Critical);
}

#[test]
fn error_id_long_names_do_not_collide() {
    let id_a = make_error_id(
        "Pod",
        Some("very-long-production-namespace"),
        "extremely-long-microservice-deployment-pod-name-shard-001",
        "status",
    );
    let id_b = make_error_id(
        "Pod",
        Some("very-long-production-namespace"),
        "extremely-long-microservice-deployment-pod-name-shard-002",
        "status",
    );
    assert_ne!(id_a, id_b);
    assert!(id_a.len() <= 63 && id_b.len() <= 63);
    assert!(id_a
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
}

#[test]
fn inspect_pod_issue_detects_init_container_and_failed_phase() {
    let init_pod = Pod {
        status: Some(PodStatus {
            phase: Some("Pending".to_string()),
            init_container_statuses: Some(vec![ContainerStatus {
                name: "init-db".to_string(),
                state: Some(ContainerState {
                    waiting: Some(ContainerStateWaiting {
                        reason: Some("CrashLoopBackOff".to_string()),
                        message: Some("back-off 10s".to_string()),
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            }]),
            ..Default::default()
        }),
        ..Default::default()
    };
    let init_issue = inspect_pod_issue(&init_pod, &[]).expect("should detect init failure");
    assert_eq!(init_issue.0, ErrorSeverity::Critical);
    assert!(init_issue.1.contains("init/init-db: CrashLoopBackOff"));

    let failed_pod = Pod {
        status: Some(PodStatus {
            phase: Some("Failed".to_string()),
            reason: Some("DeadlineExceeded".to_string()),
            message: Some(
                "Pod was active on the node longer than the specified deadline".to_string(),
            ),
            ..Default::default()
        }),
        ..Default::default()
    };
    let failed_issue = inspect_pod_issue(&failed_pod, &[]).expect("should detect Failed phase");
    assert_eq!(failed_issue.0, ErrorSeverity::Critical);
    assert!(failed_issue.1.contains("DeadlineExceeded"));
}

#[tokio::test]
async fn api_events_rejects_invalid_selector_chars() {
    let state = AppState::new(None, None, None);
    let app = build_router(state);

    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/events?kind=Pod,status=Running")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[test]
fn inspect_pod_issue_skips_fresh_container_creating() {
    use chrono::Utc;
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;

    let mut fresh_pod = Pod::default();
    fresh_pod.metadata.creation_timestamp = Some(Time(Utc::now()));
    fresh_pod.status = Some(PodStatus {
        phase: Some("Pending".to_string()),
        container_statuses: Some(vec![ContainerStatus {
            name: "app".to_string(),
            state: Some(ContainerState {
                waiting: Some(ContainerStateWaiting {
                    reason: Some("ContainerCreating".to_string()),
                    message: None,
                }),
                ..Default::default()
            }),
            ..Default::default()
        }]),
        ..Default::default()
    });
    assert!(inspect_pod_issue(&fresh_pod, &[]).is_none());
}
