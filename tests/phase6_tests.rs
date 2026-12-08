use std::collections::BTreeMap;

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use chrono::{Duration, Utc};
use http_body_util::BodyExt;
use k8s_openapi::api::core::v1::{
    ConfigMap, Container, PersistentVolumeClaim, Pod, PodSpec, PodStatus, Service, ServiceSpec,
};
use kube::api::ObjectMeta;
use serde_json::json;
use tower::ServiceExt;

use kubeguard::{
    ai::redact_sensitive,
    api::{build_router, AppState},
    collectors::hygiene::{collect_hygiene, compute_health_score, HygieneInputs},
    crd::{
        ErrorComponent, ErrorSeverity, FindingStatus, IncidentPhase, SystemError, SystemErrorSpec,
    },
    lifecycle::FindingTracker,
    mcp::{handle_jsonrpc_request, JsonRpcRequest},
    models::{ErrorRecord, HygieneCategory, IncidentRecord, MonitorSnapshot},
    notify::{AlertKind, NotificationConfig, NotificationDispatcher},
    rca::rules::evaluate_causal_rules,
};

fn make_error(
    id: &str,
    ns: Option<&str>,
    kind: &str,
    name: &str,
    severity: ErrorSeverity,
    symptom: &str,
    log_snippet: Option<&str>,
) -> ErrorRecord {
    ErrorRecord {
        id: id.to_string(),
        severity,
        component: ErrorComponent::Pod,
        namespace: ns.map(ToString::to_string),
        resource_kind: kind.to_string(),
        resource_name: name.to_string(),
        timestamp: "2026-12-07T00:00:00Z".to_string(),
        symptom: symptom.to_string(),
        events: Vec::new(),
        log_snippet: log_snippet.map(ToString::to_string),
        suggested_commands: vec![format!(
            "kubectl describe pod {name} -n {}",
            ns.unwrap_or("default")
        )],
        fingerprint: Some(format!("fp-{id}")),
        first_seen: None,
        last_seen: None,
        occurrences: None,
        resolved_at: None,
        status: Some(FindingStatus::Active),
        confidence: Some(90),
        impact: None,
        evidence_refs: Vec::new(),
        related_resources: Vec::new(),
        recommended_actions: Vec::new(),
        runbook_url: None,
    }
}

#[test]
fn lifecycle_hydrates_from_existing_system_errors() {
    let existing = vec![SystemError {
        metadata: ObjectMeta {
            name: Some("se-pod-app-1".to_string()),
            namespace: Some("prod".to_string()),
            ..Default::default()
        },
        spec: SystemErrorSpec {
            severity: ErrorSeverity::Critical,
            component: ErrorComponent::Pod,
            namespace: Some("prod".to_string()),
            resource_kind: "Pod".to_string(),
            resource_name: "app-1".to_string(),
            timestamp: "2026-12-06T10:00:00Z".to_string(),
            symptom: "CrashLoopBackOff".to_string(),
            events: Vec::new(),
            log_snippet: None,
            suggested_commands: Vec::new(),
            fingerprint: Some("fp-app-1".to_string()),
            first_seen: Some("2026-12-06T08:00:00Z".to_string()),
            last_seen: Some("2026-12-06T10:00:00Z".to_string()),
            occurrences: Some(7),
            resolved_at: None,
            status: Some(FindingStatus::Active),
            confidence: None,
            impact: None,
            evidence_refs: Vec::new(),
            related_resources: Vec::new(),
            recommended_actions: Vec::new(),
            runbook_url: None,
        },
    }];

    let mut tracker = FindingTracker::new();
    tracker.hydrate_from_crds(&existing);
    assert_eq!(tracker.tracked_len(), 1);

    let mut err = make_error(
        "se-pod-app-1",
        Some("prod"),
        "Pod",
        "app-1",
        ErrorSeverity::Critical,
        "CrashLoopBackOff",
        None,
    );
    err.fingerprint = Some("fp-app-1".to_string());

    let out = tracker.apply(vec![err], "2026-12-07T00:00:00Z");
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].first_seen.as_deref(), Some("2026-12-06T08:00:00Z"));
    assert_eq!(out[0].occurrences, Some(8));
}

#[tokio::test]
async fn optional_api_token_protects_api_and_allows_healthz() {
    let state = AppState::new(None, None, None).with_api_token(Some("super-secret".to_string()));
    let app = build_router(state);

    // /healthz remains public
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

    // /api/status without token -> 401
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // /api/status with Bearer token -> 200
    let bearer_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .header(header::AUTHORIZATION, "Bearer super-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bearer_ok.status(), StatusCode::OK);

    // /api/status with query token (for SSE EventSource) -> 200
    let query_ok = app
        .oneshot(
            Request::builder()
                .uri("/api/status?token=super-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(query_ok.status(), StatusCode::OK);
}

#[test]
fn notification_dispatcher_dedup_escalation_and_resolved() {
    let cfg = NotificationConfig {
        telegram_bot_token: None,
        telegram_chat_id: None,
        discord_webhook_url: Some("https://discord.example/hook".to_string()),
        slack_webhook_url: None,
        webhook_url: None,
        cooldown_seconds: 900,
    };
    let mut dispatcher = NotificationDispatcher::new(cfg);

    let mut inc = IncidentRecord {
        id: "inc-1".to_string(),
        title: "Pod api crashing".to_string(),
        severity: ErrorSeverity::Warning,
        namespace: Some("prod".to_string()),
        phase: IncidentPhase::Open,
        root_cause_candidates: Vec::new(),
        confidence: 90,
        finding_refs: vec!["se-1".to_string()],
        related_resources: Vec::new(),
        timeline_start: "2026-12-07T00:00:00Z".to_string(),
        timeline_end: "2026-12-07T00:00:00Z".to_string(),
        evidence_count: 1,
        recommended_actions: Vec::new(),
        suggested_checks: vec!["kubectl describe pod api -n prod".to_string()],
        alternative_hypotheses: Vec::new(),
        timeline: Vec::new(),
        fingerprint: "fp-inc-1".to_string(),
        silenced: false,
        silenced_until: None,
    };

    let t0 = Utc::now();
    let alerts1 = dispatcher.evaluate_diff(&[inc.clone()], t0);
    assert_eq!(alerts1.len(), 1);
    assert_eq!(alerts1[0].kind, AlertKind::New);

    let err = make_error(
        "se-1",
        Some("prod"),
        "Pod",
        "api",
        ErrorSeverity::Warning,
        "CrashLoopBackOff",
        Some("panic: out of memory"),
    );
    let md = NotificationDispatcher::format_alert_markdown(&alerts1[0], &[err]);
    assert!(md.contains("[NEW INCIDENT]"));
    assert!(md.contains("panic: out of memory"));
    assert!(md.contains("kubectl describe pod api -n prod"));

    // Within cooldown, same severity -> suppressed
    let alerts2 = dispatcher.evaluate_diff(&[inc.clone()], t0 + Duration::seconds(60));
    assert!(alerts2.is_empty());

    // Escalate Warning -> Critical -> immediate alert
    inc.severity = ErrorSeverity::Critical;
    let alerts3 = dispatcher.evaluate_diff(&[inc], t0 + Duration::seconds(120));
    assert_eq!(alerts3.len(), 1);
    assert_eq!(alerts3[0].kind, AlertKind::Escalated);

    // Incident disappears -> Resolved alert
    let alerts4 = dispatcher.evaluate_diff(&[], t0 + Duration::seconds(180));
    assert_eq!(alerts4.len(), 1);
    assert_eq!(alerts4[0].kind, AlertKind::Resolved);
}

#[test]
fn hygiene_scanner_detects_orphans_and_computes_health_score() {
    let mut labels = BTreeMap::new();
    labels.insert("app".to_string(), "missing".to_string());

    let pod = Pod {
        metadata: ObjectMeta {
            name: Some("web-1".to_string()),
            namespace: Some("app".to_string()),
            ..Default::default()
        },
        spec: Some(PodSpec {
            containers: vec![Container {
                name: "web".to_string(),
                image: Some("nginx:latest".to_string()),
                ..Default::default()
            }],
            ..Default::default()
        }),
        status: Some(PodStatus {
            phase: Some("Running".to_string()),
            ..Default::default()
        }),
    };

    let pvc = PersistentVolumeClaim {
        metadata: ObjectMeta {
            name: Some("orphan-data".to_string()),
            namespace: Some("app".to_string()),
            ..Default::default()
        },
        ..Default::default()
    };

    let cm = ConfigMap {
        metadata: ObjectMeta {
            name: Some("orphan-cfg".to_string()),
            namespace: Some("app".to_string()),
            ..Default::default()
        },
        ..Default::default()
    };

    let svc = Service {
        metadata: ObjectMeta {
            name: Some("orphan-svc".to_string()),
            namespace: Some("app".to_string()),
            ..Default::default()
        },
        spec: Some(ServiceSpec {
            selector: Some(labels),
            ..Default::default()
        }),
        ..Default::default()
    };

    let findings = collect_hygiene(
        HygieneInputs {
            pods: &[pod],
            pvcs: &[pvc],
            services: &[svc],
            configmaps: &[cm],
            jobs: &[],
        },
        &["*".to_string()],
    );

    assert!(findings
        .iter()
        .any(|f| f.category == HygieneCategory::Orphaned && f.resource_name == "orphan-data"));
    assert!(findings
        .iter()
        .any(|f| f.category == HygieneCategory::Orphaned && f.resource_name == "orphan-cfg"));
    assert!(findings
        .iter()
        .any(|f| f.category == HygieneCategory::Orphaned && f.resource_name == "orphan-svc"));
    assert!(findings
        .iter()
        .any(|f| f.category == HygieneCategory::BestPractice && f.issue.contains(":latest")));
    assert!(findings.iter().any(
        |f| f.category == HygieneCategory::BestPractice && f.issue.contains("resources.limits")
    ));

    let snap = MonitorSnapshot {
        hygiene: findings,
        ..Default::default()
    };
    let score = compute_health_score(&snap);
    assert!((80..100).contains(&score));
}

#[test]
fn expanded_rca_rules_detect_oom_dns_and_disk_pressure() {
    let snap = MonitorSnapshot::default();

    let oom = make_error(
        "e1",
        Some("prod"),
        "Pod",
        "worker-1",
        ErrorSeverity::Critical,
        "Container terminated with OOMKilled (exit code 137)",
        None,
    );
    let eval_oom = evaluate_causal_rules(&[&oom], &snap);
    assert!(eval_oom
        .candidates
        .iter()
        .any(|c| c.rule_id == "pod-oom-killed"));

    let dns = make_error(
        "e2",
        Some("prod"),
        "Pod",
        "api-1",
        ErrorSeverity::Warning,
        "App log matched error pattern",
        Some("dial tcp: lookup db.internal on 10.43.0.10:53: i/o timeout"),
    );
    let eval_dns = evaluate_causal_rules(&[&dns], &snap);
    assert!(eval_dns
        .candidates
        .iter()
        .any(|c| c.rule_id == "coredns-dns-failure"));

    let disk = make_error(
        "e3",
        Some("prod"),
        "Pod",
        "etl-1",
        ErrorSeverity::Critical,
        "Pod evicted due to ephemeral-storage limit",
        Some("write error: no space left on device"),
    );
    let eval_disk = evaluate_causal_rules(&[&disk], &snap);
    assert!(eval_disk
        .candidates
        .iter()
        .any(|c| c.rule_id == "ephemeral-storage-pressure"));
}

#[tokio::test]
async fn ai_redact_and_unconfigured_explain_endpoint() {
    let raw = "Authorization: Bearer abc123.def password=mysecret ip=10.244.1.25";
    let (redacted, count) = redact_sensitive(raw);
    assert!(count >= 3);
    assert!(!redacted.contains("abc123.def"));
    assert!(!redacted.contains("mysecret"));
    assert!(!redacted.contains("10.244.1.25"));

    let state = AppState::new(None, None, None);
    let app = build_router(state);
    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/incidents/inc-1/explain")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let txt = String::from_utf8_lossy(&bytes);
    assert!(txt.contains("KUBEGUARD_AI_PROVIDER"));
}

#[tokio::test]
async fn mcp_server_initialize_and_tools_list() {
    let client = reqwest::Client::new();
    let init = handle_jsonrpc_request(
        JsonRpcRequest {
            jsonrpc: Some("2.0".to_string()),
            id: Some(json!(1)),
            method: "initialize".to_string(),
            params: json!({}),
        },
        &client,
        "http://127.0.0.1:8080",
        None,
    )
    .await
    .unwrap();
    assert_eq!(init.result.unwrap()["serverInfo"]["name"], "kubeguard-mcp");

    let tools = handle_jsonrpc_request(
        JsonRpcRequest {
            jsonrpc: Some("2.0".to_string()),
            id: Some(json!(2)),
            method: "tools/list".to_string(),
            params: json!({}),
        },
        &client,
        "http://127.0.0.1:8080",
        None,
    )
    .await
    .unwrap();
    let arr = tools.result.unwrap()["tools"].as_array().unwrap().clone();
    assert_eq!(arr.len(), 5);
}

#[tokio::test]
async fn yaml_endpoint_forbids_secrets_and_incident_silence_updates_health_score() {
    let state = AppState::new(None, None, None);
    let inc = IncidentRecord {
        id: "inc-noisy".to_string(),
        title: "Noisy log warning".to_string(),
        severity: ErrorSeverity::Warning,
        namespace: Some("aiops".to_string()),
        phase: IncidentPhase::Open,
        root_cause_candidates: Vec::new(),
        confidence: 80,
        finding_refs: Vec::new(),
        related_resources: Vec::new(),
        timeline_start: "2026-12-08T00:00:00Z".to_string(),
        timeline_end: "2026-12-08T00:00:00Z".to_string(),
        evidence_count: 1,
        recommended_actions: Vec::new(),
        suggested_checks: Vec::new(),
        alternative_hypotheses: Vec::new(),
        timeline: Vec::new(),
        fingerprint: "fp-noisy-1".to_string(),
        silenced: false,
        silenced_until: None,
    };
    {
        let mut snap = MonitorSnapshot {
            incidents: vec![inc],
            ..Default::default()
        };
        snap.health_score = compute_health_score(&snap);
        assert_eq!(snap.health_score, 95);
        *state.snapshot.write().await = std::sync::Arc::new(snap);
    }

    let app = build_router(state.clone());

    // 1. Secret YAML must be strictly forbidden (403)
    let secret_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/resource/yaml?kind=Secret&namespace=default&name=db-pass")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(secret_res.status(), StatusCode::FORBIDDEN);

    // 2. Silence incident -> health score recovers to 100
    let silence_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/incidents/inc-noisy/silence")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"durationSeconds":3600,"reason":"known noise"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(silence_res.status(), StatusCode::OK);
    {
        let snap = state.snapshot.read().await;
        assert!(snap.incidents[0].silenced);
        assert_eq!(snap.health_score, 100);
    }

    // 3. Unsilence -> health score drops back to 95
    let unsilence_res = app
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/incidents/inc-noisy/silence")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unsilence_res.status(), StatusCode::OK);
    {
        let snap = state.snapshot.read().await;
        assert!(!snap.incidents[0].silenced);
        assert_eq!(snap.health_score, 95);
    }
}

#[test]
fn ha_hygiene_detects_colocated_replicas_spof_and_node_imbalance() {
    use kubeguard::collectors::hygiene::collect_ha_hygiene;
    use kubeguard::models::{IngressSummary, NodeSummary, PodSummary, WorkloadSummary};

    let nodes = vec![
        NodeSummary {
            name: "server-tang1".to_string(),
            ready: true,
            memory_allocatable: "32Gi".to_string(),
            memory_usage: Some("2Gi".to_string()),
            ..Default::default()
        },
        NodeSummary {
            name: "server-tang4".to_string(),
            ready: true,
            memory_allocatable: "32Gi".to_string(),
            memory_usage: Some("16Gi".to_string()),
            ..Default::default()
        },
    ];
    let workloads = vec![
        WorkloadSummary {
            kind: "Deployment".to_string(),
            namespace: "anhvan".to_string(),
            name: "anhvan-app".to_string(),
            desired: 2,
            ready: 2,
            healthy: true,
            issue: None,
        },
        WorkloadSummary {
            kind: "Deployment".to_string(),
            namespace: "kube-system".to_string(),
            name: "traefik".to_string(),
            desired: 1,
            ready: 1,
            healthy: true,
            issue: None,
        },
    ];
    let pods = vec![
        PodSummary {
            namespace: "anhvan".to_string(),
            name: "anhvan-app-rs-1".to_string(),
            phase: "Running".to_string(),
            node_name: Some("server-tang4".to_string()),
            owner_kind: Some("ReplicaSet".to_string()),
            owner_name: Some("anhvan-app-rs".to_string()),
            ..Default::default()
        },
        PodSummary {
            namespace: "anhvan".to_string(),
            name: "anhvan-app-rs-2".to_string(),
            phase: "Running".to_string(),
            node_name: Some("server-tang4".to_string()),
            owner_kind: Some("ReplicaSet".to_string()),
            owner_name: Some("anhvan-app-rs".to_string()),
            ..Default::default()
        },
    ];
    let ingresses = vec![IngressSummary {
        namespace: "anhvan".to_string(),
        name: "anhvan-ingress".to_string(),
        hosts: vec!["anhvan.onprem.site".to_string()],
        healthy: true,
        ..Default::default()
    }];
    let mut rs_owners = std::collections::HashMap::new();
    rs_owners.insert(
        ("anhvan".to_string(), "anhvan-app-rs".to_string()),
        "anhvan-app".to_string(),
    );

    let findings = collect_ha_hygiene(
        &workloads,
        &pods,
        &ingresses,
        &nodes,
        &rs_owners,
        &["*".to_string()],
    );
    assert!(findings.iter().any(|f| f.issue.contains("colocated")));
    assert!(findings.iter().any(|f| f.issue.contains("Single replica (SPOF)")));
    assert!(findings.iter().any(|f| f.issue.contains("Node memory imbalance")));
}
