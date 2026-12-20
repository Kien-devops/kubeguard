use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use kubeguard::{
    api::{
        build_router, parse_cpu_millicores, parse_memory_bytes, AppState, MetricsHistoryStore,
    },
    models::{MonitorSnapshot, MutationPolicy, NodeSummary, TopologyEdge, TopologyGraph, TopologyNode},
    mutations::{compute_blast_radius, compute_unified_diff, guard_mutation},
    sync::AutoRemediationLimiter,
};
use serde_json::Value;
use tower::ServiceExt;

#[test]
fn guard_mutation_enforces_zero_trust_rules() {
    let mut policy = MutationPolicy::default();

    // Disabled by default
    let err = guard_mutation(&policy, "Deployment", Some("default"), false, false).unwrap_err();
    assert_eq!(err.0, StatusCode::FORBIDDEN);

    // Enabled without token => still blocked
    policy.enabled = true;
    policy.effective_enabled = false;
    let err = guard_mutation(&policy, "Deployment", Some("default"), false, false).unwrap_err();
    assert_eq!(err.0, StatusCode::FORBIDDEN);

    // Fully enabled
    policy.token_configured = true;
    policy.effective_enabled = true;

    // Secret is ALWAYS blocked regardless of force_protected
    let err = guard_mutation(&policy, "Secret", Some("default"), false, true).unwrap_err();
    assert_eq!(err.0, StatusCode::FORBIDDEN);
    let err = guard_mutation(&policy, "secret", Some("default"), true, true).unwrap_err();
    assert_eq!(err.0, StatusCode::FORBIDDEN);

    // Protected namespace delete is ALWAYS blocked
    let err = guard_mutation(&policy, "Deployment", Some("kube-system"), true, true).unwrap_err();
    assert_eq!(err.0, StatusCode::FORBIDDEN);
    let err = guard_mutation(&policy, "Namespace", Some("kubeguard-system"), true, true).unwrap_err();
    assert_eq!(err.0, StatusCode::FORBIDDEN);

    // Protected namespace mutate requires force_protected
    let err = guard_mutation(&policy, "Deployment", Some("kube-system"), false, false).unwrap_err();
    assert_eq!(err.0, StatusCode::FORBIDDEN);
    assert!(guard_mutation(&policy, "Deployment", Some("kube-system"), false, true).is_ok());

    // Normal namespace allowed
    assert!(guard_mutation(&policy, "Deployment", Some("default"), false, false).is_ok());
    assert!(guard_mutation(&policy, "Deployment", Some("default"), true, false).is_ok());
}

#[test]
fn unified_diff_and_blast_radius_work() {
    assert_eq!(compute_unified_diff("a: 1\n", "a: 1\n"), "");
    let diff = compute_unified_diff("replicas: 1\nimage: nginx:1\n", "replicas: 3\nimage: nginx:1\n");
    assert!(diff.contains("- replicas: 1"));
    assert!(diff.contains("+ replicas: 3"));

    let graph = TopologyGraph {
        nodes: vec![
            TopologyNode {
                id: "Ingress:default/web".to_string(),
                kind: "Ingress".to_string(),
                namespace: Some("default".to_string()),
                name: "web".to_string(),
                healthy: true,
                status_label: None,
            },
            TopologyNode {
                id: "Service:default/web-svc".to_string(),
                kind: "Service".to_string(),
                namespace: Some("default".to_string()),
                name: "web-svc".to_string(),
                healthy: true,
                status_label: None,
            },
            TopologyNode {
                id: "Pod:default/web-0".to_string(),
                kind: "Pod".to_string(),
                namespace: Some("default".to_string()),
                name: "web-0".to_string(),
                healthy: true,
                status_label: None,
            },
        ],
        edges: vec![
            TopologyEdge {
                from: "Ingress:default/web".to_string(),
                to: "Service:default/web-svc".to_string(),
                relation: "routes-to".to_string(),
            },
            TopologyEdge {
                from: "Service:default/web-svc".to_string(),
                to: "Pod:default/web-0".to_string(),
                relation: "selects".to_string(),
            },
        ],
    };

    let report = compute_blast_radius(&graph, "Service", Some("default"), "web-svc");
    assert_eq!(report.impacted.len(), 2);
    assert!(report.warnings.iter().any(|w| w.contains("Ingress")));
    assert!(report.warnings.iter().any(|w| w.contains("Pod")));
}

#[test]
fn metrics_history_and_parsers_work() {
    assert_eq!(parse_cpu_millicores("250m"), 250);
    assert_eq!(parse_cpu_millicores("2"), 2000);
    assert_eq!(parse_cpu_millicores("50000000n"), 50);
    assert_eq!(parse_memory_bytes("128Mi"), 128 * 1024 * 1024);
    assert_eq!(parse_memory_bytes("1Gi"), 1024 * 1024 * 1024);

    let mut store = MetricsHistoryStore::default();
    let snap = MonitorSnapshot {
        nodes: vec![NodeSummary {
            name: "node-1".to_string(),
            ready: true,
            cpu_usage: Some("500m".to_string()),
            memory_usage: Some("512Mi".to_string()),
            ..NodeSummary::default()
        }],
        ..MonitorSnapshot::default()
    };

    for i in 0..35 {
        store.record_snapshot(&snap, &format!("2026-01-01T00:00:{i:02}Z"));
    }
    let out = store.snapshot();
    assert_eq!(out.nodes["node-1"].len(), 30);
    assert_eq!(out.nodes["node-1"][0].cpu_millicores, 500);
}

#[test]
fn auto_remediation_limiter_enforces_cooldown_and_hourly_cap() {
    let mut lim = AutoRemediationLimiter::default();
    assert!(lim.can_execute("target-a", 1000, 300, 2));
    lim.record("target-a", 1000);

    // Within cooldown
    assert!(!lim.can_execute("target-a", 1100, 300, 2));
    // Different target allowed
    assert!(lim.can_execute("target-b", 1100, 300, 2));
    lim.record("target-b", 1100);

    // Hourly cap reached
    assert!(!lim.can_execute("target-c", 1200, 300, 2));

    // After 1 hour, window frees up
    assert!(lim.can_execute("target-c", 4700, 300, 2));
}

#[tokio::test]
async fn router_exposes_phase7_endpoints_and_audit() {
    let state = AppState::new(None, None, None).with_api_token(None);
    let app = build_router(state);

    // /api/policies includes mutations and autoRemediation
    let res = app
        .clone()
        .oneshot(Request::builder().uri("/api/policies").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(json.get("mutations").is_some());
    assert!(json.get("autoRemediation").is_some());
    assert_eq!(json["mutations"]["enabled"], false);

    // Delete with mismatched confirmName returns 400
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/resources")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"kind":"Deployment","namespace":"default","name":"web","confirmName":"wrong"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // Kill switch flips policy and records audit entry
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/policies/kill-switch")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"active":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let ks: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(ks["killSwitch"], true);

    let res = app
        .clone()
        .oneshot(Request::builder().uri("/api/audit").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let audit: Vec<Value> = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0]["action"], "KillSwitchOn");

    // Blast radius & metrics history respond 200
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/resources/blast-radius?kind=Service&namespace=default&name=web")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/metrics/history")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}
