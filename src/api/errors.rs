use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use tokio::sync::mpsc::error::TrySendError;
use tracing::{info, warn};

use crate::{
    ai::{explain_incident, AiConfig},
    api::{paginate_slice, AppState},
    crd::{ApprovalStatus, RemediationAction, RemediationPhase},
    export::render_markdown_report,
    models::{compute_fingerprint, ErrorRecord, IncidentRecord, RemediationRecord},
    remediation::{execute_cluster_remediation, persist_remediation_run_cr},
    validation::is_valid_selector_value,
};

const MAX_REMEDIATIONS: usize = 200;
const MAX_REMEDIATION_REASON_LEN: usize = 500;

#[derive(Debug, Default, Deserialize)]
pub struct ErrorFilterQuery {
    pub namespace: Option<String>,
    pub severity: Option<String>,
    pub component: Option<String>,
    pub search: Option<String>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ExportQuery {
    pub format: Option<String>,
    pub namespace: Option<String>,
    pub severity: Option<String>,
    pub component: Option<String>,
    pub search: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct IncidentFilterQuery {
    pub namespace: Option<String>,
    pub severity: Option<String>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateRemediationRequest {
    pub action: RemediationAction,
    pub target_kind: String,
    pub target_namespace: Option<String>,
    pub target_name: String,
    pub replicas: Option<i32>,
    pub reason: String,
    pub incident_ref: Option<String>,
    pub requested_by: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApproveRemediationRequest {
    pub approved_by: String,
    pub approve: bool,
}

fn filter_errors(
    errors: &[ErrorRecord],
    namespace: Option<&str>,
    severity: Option<&str>,
    component: Option<&str>,
    search: Option<&str>,
) -> Vec<ErrorRecord> {
    let search_lc = search
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());

    errors
        .iter()
        .filter(|err| {
            if let Some(ns) = namespace.filter(|s| !s.is_empty() && *s != "all") {
                let err_ns = err.namespace.as_deref().unwrap_or("cluster");
                if !err_ns.eq_ignore_ascii_case(ns) {
                    return false;
                }
            }
            if let Some(sev) = severity.filter(|s| !s.is_empty() && *s != "all") {
                let err_sev = format!("{:?}", err.severity);
                if !err_sev.eq_ignore_ascii_case(sev) {
                    return false;
                }
            }
            if let Some(comp) = component.filter(|s| !s.is_empty() && *s != "all") {
                let err_comp = format!("{:?}", err.component);
                if !err_comp.eq_ignore_ascii_case(comp) {
                    return false;
                }
            }
            if let Some(q) = &search_lc {
                let hay = format!(
                    "{} {} {} {}",
                    err.resource_name,
                    err.resource_kind,
                    err.symptom,
                    err.namespace.as_deref().unwrap_or("")
                )
                .to_ascii_lowercase();
                if !hay.contains(q) {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect()
}

pub async fn api_errors(
    State(state): State<AppState>,
    Query(query): Query<ErrorFilterQuery>,
) -> impl IntoResponse {
    let snap = state.snapshot.read().await;
    let filtered = filter_errors(
        &snap.errors,
        query.namespace.as_deref(),
        query.severity.as_deref(),
        query.component.as_deref(),
        query.search.as_deref(),
    );
    let (paged, total) = paginate_slice(&filtered, query.offset, query.limit, 500);
    let mut headers = HeaderMap::new();
    if let Ok(val) = HeaderValue::from_str(&total.to_string()) {
        headers.insert("X-Total-Count", val);
    }
    (StatusCode::OK, headers, Json(paged))
}

pub async fn api_errors_export(
    State(state): State<AppState>,
    Query(query): Query<ExportQuery>,
) -> impl IntoResponse {
    let format = query.format.as_deref().unwrap_or("md").to_ascii_lowercase();
    if format != "md" && format != "json" {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": format!("Unsupported export format '{format}'. Allowed formats: md, json")
            })),
        )
            .into_response();
    }

    let snap = state.snapshot.read().await;
    let filtered = filter_errors(
        &snap.errors,
        query.namespace.as_deref(),
        query.severity.as_deref(),
        query.component.as_deref(),
        query.search.as_deref(),
    );

    if format == "json" {
        let body = serde_json::to_string_pretty(&filtered).unwrap_or_else(|_| "[]".to_string());
        (
            StatusCode::OK,
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/json; charset=utf-8"),
                ),
                (
                    header::CONTENT_DISPOSITION,
                    HeaderValue::from_static("attachment; filename=\"kubeguard-errors.json\""),
                ),
            ],
            body,
        )
            .into_response()
    } else {
        let body = render_markdown_report(&filtered);
        (
            StatusCode::OK,
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/markdown; charset=utf-8"),
                ),
                (
                    header::CONTENT_DISPOSITION,
                    HeaderValue::from_static("attachment; filename=\"kubeguard-errors.md\""),
                ),
            ],
            body,
        )
            .into_response()
    }
}

pub async fn api_incidents(
    State(state): State<AppState>,
    Query(query): Query<IncidentFilterQuery>,
) -> impl IntoResponse {
    let snap = state.snapshot.read().await;
    let filtered: Vec<IncidentRecord> = snap
        .incidents
        .iter()
        .filter(|inc| {
            if let Some(ns) = query
                .namespace
                .as_deref()
                .filter(|s| !s.is_empty() && *s != "all")
            {
                let inc_ns = inc.namespace.as_deref().unwrap_or("cluster");
                if !inc_ns.eq_ignore_ascii_case(ns) {
                    return false;
                }
            }
            if let Some(sev) = query
                .severity
                .as_deref()
                .filter(|s| !s.is_empty() && *s != "all")
            {
                let inc_sev = format!("{:?}", inc.severity);
                if !inc_sev.eq_ignore_ascii_case(sev) {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect();

    let (paged, total) = paginate_slice(&filtered, query.offset, query.limit, 200);
    let mut headers = HeaderMap::new();
    if let Ok(val) = HeaderValue::from_str(&total.to_string()) {
        headers.insert("X-Total-Count", val);
    }
    (StatusCode::OK, headers, Json(paged))
}

pub async fn api_incident_detail(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let snap = state.snapshot.read().await;
    match snap.incidents.iter().find(|i| i.id == id) {
        Some(inc) => (StatusCode::OK, Json(inc.clone())).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": format!("Incident '{id}' not found") })),
        )
            .into_response(),
    }
}

pub async fn api_incident_explain(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let Some(config) = AiConfig::from_env() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({
                "error": "AI Explain is not configured. Set KUBEGUARD_AI_PROVIDER (gemini|openai|ollama) and KUBEGUARD_AI_API_KEY (or KUBEGUARD_AI_BASE_URL for Ollama)."
            })),
        )
            .into_response();
    };

    let snap = state.snapshot.read().await.clone();
    let Some(inc) = snap.incidents.iter().find(|i| i.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": format!("Incident '{id}' not found") })),
        )
            .into_response();
    };

    let findings: Vec<&ErrorRecord> = snap
        .errors
        .iter()
        .filter(|e| inc.finding_refs.contains(&e.id))
        .collect();

    match explain_incident(&config, inc, &findings).await {
        Ok(resp) => (StatusCode::OK, Json(resp)).into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": err })),
        )
            .into_response(),
    }
}

pub async fn api_list_remediations(State(state): State<AppState>) -> impl IntoResponse {
    let list = state.remediations.read().await.clone();
    Json(list)
}

pub async fn api_create_remediation(
    State(state): State<AppState>,
    Json(req): Json<CreateRemediationRequest>,
) -> impl IntoResponse {
    if !is_valid_selector_value(&req.target_kind) || !is_valid_selector_value(&req.target_name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Invalid targetKind or targetName" })),
        )
            .into_response();
    }

    let target_namespace = match req
        .target_namespace
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(ns) => {
            if !is_valid_selector_value(ns) {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "Invalid targetNamespace" })),
                )
                    .into_response();
            }
            Some(ns.to_string())
        }
        None => None,
    };

    let reason = req.reason.trim().to_string();
    if reason.is_empty() || reason.len() > MAX_REMEDIATION_REASON_LEN {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": format!("reason must be 1..={MAX_REMEDIATION_REASON_LEN} characters")
            })),
        )
            .into_response();
    }

    if let Some(replicas) = req.replicas {
        if !(0..=100).contains(&replicas) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "replicas must be between 0 and 100" })),
            )
                .into_response();
        }
    } else if req.action == RemediationAction::ScaleWorkload {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "replicas is required for ScaleWorkload" })),
        )
            .into_response();
    }

    let policy = state.remediation_policy.read().await.clone();
    if !policy.allowed_actions.contains(&req.action) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Action is not permitted by policy" })),
        )
            .into_response();
    }

    let now = Utc::now().to_rfc3339();
    let fp = compute_fingerprint(&[
        &format!("{:?}", req.action),
        &req.target_kind,
        target_namespace.as_deref().unwrap_or("cluster"),
        &req.target_name,
        &now,
    ]);
    let id = format!("rem-{}", &fp[..10]);

    let phase = if !policy.enabled {
        RemediationPhase::Disabled
    } else {
        RemediationPhase::PendingApproval
    };

    let record = RemediationRecord {
        id: id.clone(),
        action: req.action,
        target_kind: req.target_kind,
        target_namespace,
        target_name: req.target_name,
        replicas: req.replicas,
        reason,
        incident_ref: req.incident_ref,
        approval_status: ApprovalStatus::Pending,
        phase,
        created_at: now.clone(),
        executed_at: None,
        message: Some(if !policy.enabled {
            "Remediation execution is disabled by default policy".to_string()
        } else {
            "Awaiting explicit operator approval".to_string()
        }),
        audit_log: vec![format!(
            "{now} requested by {}",
            req.requested_by
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("ui-operator")
        )],
    };

    info!(
        audit = "remediation_requested",
        id = %record.id,
        action = ?record.action,
        target = %record.target_name,
        "Recorded remediation request"
    );

    {
        let mut guard = state.remediations.write().await;
        while guard.len() >= MAX_REMEDIATIONS {
            let evict_idx = guard
                .iter()
                .position(|r| r.approval_status != ApprovalStatus::Pending)
                .unwrap_or(0);
            guard.remove(evict_idx);
        }
        guard.push(record.clone());
    }
    if let Some(client) = state.k8s_client.read().await.clone() {
        let default_ns = state.default_namespace.clone();
        let rec_clone = record.clone();
        tokio::spawn(async move {
            persist_remediation_run_cr(&client, &default_ns, &rec_clone, None).await;
        });
    }
    (StatusCode::CREATED, Json(record)).into_response()
}

pub async fn api_approve_remediation(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<ApproveRemediationRequest>,
) -> impl IntoResponse {
    let approved_by = req.approved_by.trim().to_string();
    if approved_by.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "approvedBy must not be empty" })),
        )
            .into_response();
    }

    let policy = state.remediation_policy.read().await.clone();
    let now = Utc::now().to_rfc3339();

    let mut guard = state.remediations.write().await;
    let Some(item) = guard.iter_mut().find(|r| r.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": format!("Remediation '{id}' not found") })),
        )
            .into_response();
    };

    if item.approval_status != ApprovalStatus::Pending {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": "Remediation has already been finalized" })),
        )
            .into_response();
    }

    if !req.approve {
        item.approval_status = ApprovalStatus::Rejected;
        item.phase = RemediationPhase::Rejected;
        item.message = Some(format!("Rejected by {approved_by}"));
        item.audit_log
            .push(format!("{now} rejected by {approved_by}"));
        info!(audit = "remediation_rejected", id = %item.id, by = %approved_by);
        return (StatusCode::OK, Json(item.clone())).into_response();
    }

    if !policy.enabled {
        warn!(audit = "remediation_blocked", id = %item.id, "Remediation policy is disabled");
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": "Remediation execution is disabled by policy (enable explicitly before approving execution)"
            })),
        )
            .into_response();
    }

    item.approval_status = ApprovalStatus::Approved;
    item.phase = RemediationPhase::Approved;
    item.audit_log
        .push(format!("{now} approved by {approved_by}"));

    match item.action {
        RemediationAction::RerunCollection | RemediationAction::RefreshLogs => {
            match state.rescan_tx.read().await.as_ref() {
                Some(tx) => match tx.try_send(()) {
                    Ok(()) | Err(TrySendError::Full(())) => {
                        item.phase = RemediationPhase::Succeeded;
                        item.executed_at = Some(now.clone());
                        item.message = Some(format!("Triggered {:?}", item.action));
                        item.audit_log
                            .push(format!("{now} executed {:?}", item.action));
                    }
                    Err(TrySendError::Closed(())) => {
                        item.phase = RemediationPhase::Failed;
                        item.executed_at = Some(now.clone());
                        item.message =
                            Some("Kubernetes monitor loop channel is closed".to_string());
                        item.audit_log
                            .push(format!("{now} failed: monitor channel closed"));
                    }
                },
                None => {
                    item.phase = RemediationPhase::Failed;
                    item.executed_at = Some(now.clone());
                    item.message = Some("Kubernetes monitor loop is not connected".to_string());
                    item.audit_log
                        .push(format!("{now} failed: Kubernetes client disconnected"));
                }
            }
        }
        RemediationAction::RestartRollout
        | RemediationAction::DeleteFailedPod
        | RemediationAction::ScaleWorkload => {
            let k8s_client = state.k8s_client.read().await.clone();
            match k8s_client {
                Some(client) => {
                    let record_snapshot = item.clone();
                    drop(guard);
                    let exec_res = execute_cluster_remediation(&client, &record_snapshot).await;
                    let mut guard = state.remediations.write().await;
                    if let Some(updated) = guard.iter_mut().find(|r| r.id == id) {
                        updated.executed_at = Some(now.clone());
                        match exec_res {
                            Ok(msg) => {
                                updated.phase = RemediationPhase::Succeeded;
                                updated.message = Some(msg.clone());
                                updated.audit_log.push(format!("{now} succeeded: {msg}"));
                            }
                            Err(err_msg) => {
                                updated.phase = RemediationPhase::Failed;
                                updated.message = Some(err_msg.clone());
                                updated.audit_log.push(format!("{now} failed: {err_msg}"));
                            }
                        }
                        let final_rec = updated.clone();
                        drop(guard);
                        let default_ns = state.default_namespace.clone();
                        let by = approved_by.clone();
                        let spawn_rec = final_rec.clone();
                        tokio::spawn(async move {
                            persist_remediation_run_cr(&client, &default_ns, &spawn_rec, Some(&by))
                                .await;
                        });
                        info!(
                            audit = "remediation_approved",
                            id = %final_rec.id,
                            action = ?final_rec.action,
                            phase = ?final_rec.phase,
                            by = %approved_by,
                            "Remediation processed"
                        );
                        return (StatusCode::OK, Json(final_rec)).into_response();
                    }
                    return (
                        StatusCode::NOT_FOUND,
                        Json(
                            serde_json::json!({ "error": format!("Remediation '{id}' not found") }),
                        ),
                    )
                        .into_response();
                }
                None => {
                    item.phase = RemediationPhase::Failed;
                    item.executed_at = Some(now.clone());
                    item.message = Some("Kubernetes client is not connected".to_string());
                    item.audit_log
                        .push(format!("{now} failed: Kubernetes client disconnected"));
                }
            }
        }
    }

    info!(
        audit = "remediation_approved",
        id = %item.id,
        action = ?item.action,
        phase = ?item.phase,
        by = %approved_by,
        "Remediation processed"
    );

    let out = item.clone();
    drop(guard);
    if let Some(client) = state.k8s_client.read().await.clone() {
        let default_ns = state.default_namespace.clone();
        let out_clone = out.clone();
        tokio::spawn(async move {
            persist_remediation_run_cr(&client, &default_ns, &out_clone, Some(&approved_by)).await;
        });
    }

    (StatusCode::OK, Json(out)).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SilenceIncidentRequest {
    /// Duration in seconds (None = permanent until manually unsilenced).
    pub duration_seconds: Option<i64>,
    pub reason: Option<String>,
}

/// Apply active (non-expired) silences onto a snapshot's incidents and recompute Health Score.
pub fn apply_silences_to_snapshot(
    snapshot: &mut crate::models::MonitorSnapshot,
    silences: &std::collections::HashMap<String, crate::models::IncidentSilence>,
) {
    let now = Utc::now();
    for inc in &mut snapshot.incidents {
        if let Some(rule) = silences.get(&inc.fingerprint) {
            let expired = rule
                .silenced_until
                .as_deref()
                .and_then(|ts| chrono::DateTime::parse_from_rfc3339(ts).ok())
                .map(|dt| dt.with_timezone(&Utc) <= now)
                .unwrap_or(false);
            if !expired {
                inc.silenced = true;
                inc.silenced_until = rule.silenced_until.clone();
                continue;
            }
        }
        inc.silenced = false;
        inc.silenced_until = None;
    }
    snapshot.health_score = crate::collectors::hygiene::compute_health_score(snapshot);
}

async fn republish_snapshot_with_silences(state: &AppState) {
    let silences = state.silences.read().await.clone();
    let current = state.snapshot.read().await.clone();
    let mut updated = (*current).clone();
    apply_silences_to_snapshot(&mut updated, &silences);
    let shared = std::sync::Arc::new(updated);
    let serialized =
        std::sync::Arc::new(serde_json::to_string(&*shared).unwrap_or_else(|_| "{}".to_string()));
    {
        let mut guard = state.snapshot.write().await;
        *guard = shared.clone();
    }
    {
        let mut json_guard = state.snapshot_json.write().await;
        *json_guard = (shared.clone(), serialized);
    }
    let _ = state.updates_tx.send(shared);
}

pub async fn api_list_silences(State(state): State<AppState>) -> impl IntoResponse {
    let now = Utc::now();
    let guard = state.silences.read().await;
    let active: Vec<crate::models::IncidentSilence> = guard
        .values()
        .filter(|s| {
            s.silenced_until
                .as_deref()
                .and_then(|ts| chrono::DateTime::parse_from_rfc3339(ts).ok())
                .map(|dt| dt.with_timezone(&Utc) > now)
                .unwrap_or(true)
        })
        .cloned()
        .collect();
    Json(active)
}

pub async fn api_silence_incident(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<SilenceIncidentRequest>,
) -> impl IntoResponse {
    let snap = state.snapshot.read().await.clone();
    let Some(inc) = snap
        .incidents
        .iter()
        .find(|i| i.id == id || i.fingerprint == id)
        .cloned()
    else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": format!("Incident '{id}' not found") })),
        )
            .into_response();
    };

    let now = Utc::now();
    let silenced_until = req
        .duration_seconds
        .filter(|d| *d > 0)
        .map(|secs| (now + chrono::Duration::seconds(secs.min(365 * 86_400))).to_rfc3339());

    let rule = crate::models::IncidentSilence {
        fingerprint: inc.fingerprint.clone(),
        incident_title: Some(inc.title.clone()),
        silenced_until,
        reason: req
            .reason
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty()),
        created_at: now.to_rfc3339(),
    };

    {
        let mut guard = state.silences.write().await;
        guard.insert(inc.fingerprint.clone(), rule.clone());
    }
    republish_snapshot_with_silences(&state).await;

    info!(
        audit = "incident_silenced",
        id = %inc.id,
        fingerprint = %inc.fingerprint,
        silenced_until = ?rule.silenced_until,
        "Silenced incident"
    );

    (StatusCode::OK, Json(rule)).into_response()
}

pub async fn api_unsilence_incident(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let snap = state.snapshot.read().await.clone();
    let fp = snap
        .incidents
        .iter()
        .find(|i| i.id == id || i.fingerprint == id)
        .map(|i| i.fingerprint.clone())
        .unwrap_or_else(|| id.clone());

    let removed = {
        let mut guard = state.silences.write().await;
        guard.remove(&fp).is_some()
    };
    republish_snapshot_with_silences(&state).await;

    (
        StatusCode::OK,
        Json(serde_json::json!({ "unsilenced": removed, "fingerprint": fp })),
    )
        .into_response()
}

pub async fn api_delete_silence_by_fingerprint(
    State(state): State<AppState>,
    Path(fingerprint): Path<String>,
) -> impl IntoResponse {
    let removed = {
        let mut guard = state.silences.write().await;
        guard.remove(&fingerprint).is_some()
    };
    republish_snapshot_with_silences(&state).await;

    (
        StatusCode::OK,
        Json(serde_json::json!({ "unsilenced": removed, "fingerprint": fingerprint })),
    )
        .into_response()
}
