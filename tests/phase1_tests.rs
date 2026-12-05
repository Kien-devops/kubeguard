use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use kube::CustomResourceExt;
use kubeguard::{
    crd::{
        ErrorComponent, ErrorEvent, ErrorSeverity, SystemError, SystemErrorSpec, SystemMonitor,
        SystemMonitorSpec,
    },
    server::{build_router, AppState},
};
use tower::ServiceExt;

#[test]
fn system_monitor_defaults_and_crd_schema() {
    let spec = SystemMonitorSpec::default();
    assert_eq!(spec.namespaces, vec!["*".to_string()]);
    assert!(spec.log_config.fetch_previous_logs);
    assert_eq!(spec.log_config.tail_lines, 100);
    assert!(!spec.log_config.patterns.is_empty());

    let crd = SystemMonitor::crd();
    assert_eq!(
        crd.metadata.name.as_deref(),
        Some("systemmonitors.kubeguard.io")
    );
}

#[test]
fn system_error_crd_schema_and_serialization() {
    let crd = SystemError::crd();
    assert_eq!(
        crd.metadata.name.as_deref(),
        Some("systemerrors.kubeguard.io")
    );

    let err = SystemError::new(
        "pod-api-crash",
        SystemErrorSpec {
            severity: ErrorSeverity::Critical,
            component: ErrorComponent::Pod,
            namespace: Some("default".to_string()),
            resource_kind: "Pod".to_string(),
            resource_name: "api-7f9b".to_string(),
            timestamp: "2026-12-03T10:00:00Z".to_string(),
            symptom: "CrashLoopBackOff (Exit Code 137: OOMKilled)".to_string(),
            events: vec![ErrorEvent {
                event_type: Some("Warning".to_string()),
                reason: "BackOff".to_string(),
                message: "Back-off restarting failed container".to_string(),
                count: Some(5),
                last_seen: Some("2026-12-03T09:59:50Z".to_string()),
            }],
            log_snippet: Some("fatal error: runtime: out of memory".to_string()),
            suggested_commands: vec![
                "kubectl describe pod api-7f9b -n default".to_string(),
                "kubectl logs api-7f9b -n default --previous".to_string(),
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
    );

    let yaml = serde_yaml::to_string(&err).expect("serialize SystemError");
    assert!(yaml.contains("CrashLoopBackOff"));
    assert!(yaml.contains("OOMKilled"));
}

#[tokio::test]
async fn healthz_returns_ok_and_readyz_returns_503_without_cluster() {
    let state = AppState::new(None, None, Some("no kubeconfig".to_string()));
    let app = build_router(state);

    let health_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health_res.status(), StatusCode::OK);
    let body = health_res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["status"], "ok");
    assert_eq!(json["k8sConnected"], false);

    let ready_res = app
        .oneshot(
            Request::builder()
                .uri("/readyz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ready_res.status(), StatusCode::SERVICE_UNAVAILABLE);
}
