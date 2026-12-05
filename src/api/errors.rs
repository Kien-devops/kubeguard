use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use tracing::{info, warn};

use crate::{
    api::{paginate_slice, AppState},
    crd::{ApprovalStatus, RemediationAction, RemediationPhase},
    export::render_markdown_report,
    models::{compute_fingerprint, ErrorRecord, IncidentRecord, RemediationRecord},
    validation::is_valid_selector_value,
};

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
        None,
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

    let now = Utc::now().to_rfc3339();
    let fp = compute_fingerprint(&[
        &format!("{:?}", req.action),
        &req.target_kind,
        req.target_namespace.as_deref().unwrap_or("cluster"),
        &req.target_name,
        &now,
    ]);
    let id = format!("rem-{}", &fp[..10]);
    let policy = state.remediation_policy.read().await.clone();

    let phase = if !policy.enabled {
        RemediationPhase::Disabled
    } else {
        RemediationPhase::PendingApproval
    };

    let record = RemediationRecord {
        id: id.clone(),
        action: req.action,
        target_kind: req.target_kind,
        target_namespace: req.target_namespace,
        target_name: req.target_name,
        replicas: req.replicas,
        reason: req.reason,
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
            req.requested_by.as_deref().unwrap_or("ui-operator")
        )],
    };

    info!(
        audit = "remediation_requested",
        id = %record.id,
        action = ?record.action,
        target = %record.target_name,
        "Recorded remediation request"
    );

    state.remediations.write().await.push(record.clone());
    (StatusCode::CREATED, Json(record)).into_response()
}

pub async fn api_approve_remediation(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<ApproveRemediationRequest>,
) -> impl IntoResponse {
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

    if !req.approve {
        item.approval_status = ApprovalStatus::Rejected;
        item.phase = RemediationPhase::Rejected;
        item.audit_log
            .push(format!("{now} rejected by {}", req.approved_by));
        info!(audit = "remediation_rejected", id = %item.id, by = %req.approved_by);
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
        .push(format!("{now} approved by {}", req.approved_by));

    if item.action == RemediationAction::RerunCollection {
        if let Some(tx) = state.rescan_tx.read().await.as_ref() {
            let _ = tx.try_send(());
            item.phase = RemediationPhase::Succeeded;
            item.executed_at = Some(now.clone());
            item.message = Some("Triggered immediate cluster rescan".to_string());
            item.audit_log
                .push(format!("{now} executed RerunCollection"));
        }
    }

    info!(
        audit = "remediation_approved",
        id = %item.id,
        action = ?item.action,
        by = %req.approved_by,
        "Remediation approved"
    );

    (StatusCode::OK, Json(item.clone())).into_response()
}
