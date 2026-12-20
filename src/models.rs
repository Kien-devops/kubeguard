use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::crd::{
    ApprovalStatus, ErrorComponent, ErrorEvent, ErrorSeverity, EvidenceRef, FindingStatus,
    IncidentPhase, IncidentSpec, RemediationAction, RemediationPhase, ResourceRef,
    RootCauseCandidate, SystemErrorSpec, SystemMonitorStatus,
};

/// Compute a stable 16-char hex FNV-1a fingerprint from normalized key parts.
pub fn compute_fingerprint(parts: &[&str]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for part in parts {
        for b in part.as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Deterministic, DNS-1123 compliant name (<= 63 chars) for a `SystemError`, `Incident`, or `RemediationRun` CR.
pub fn make_prefixed_cr_id(
    prefix_tag: &str,
    kind: &str,
    namespace: Option<&str>,
    name: &str,
    code: &str,
) -> String {
    let raw = match namespace {
        Some(ns) if !ns.is_empty() => format!("{prefix_tag}-{kind}-{ns}-{name}-{code}"),
        _ => format!("{prefix_tag}-{kind}-cluster-{name}-{code}"),
    };
    let mut sanitized = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.chars() {
        let c = ch.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            sanitized.push(c);
            prev_dash = false;
        } else if !prev_dash {
            sanitized.push('-');
            prev_dash = true;
        }
    }
    let trimmed = sanitized.trim_matches('-');
    if trimmed.len() <= 63 {
        trimmed.to_string()
    } else {
        let mut hash: u64 = 0xcbf29ce484222325;
        for b in raw.as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        let folded = ((hash >> 32) ^ hash) as u32;
        let prefix = trimmed[..54].trim_end_matches('-');
        if prefix.is_empty() {
            format!("{prefix_tag}-{folded:08x}")
        } else {
            format!("{prefix}-{folded:08x}")
        }
    }
}

/// Deterministic, DNS-1123 compliant name (<= 63 chars) for a `SystemError` CR.
pub fn make_error_id(kind: &str, namespace: Option<&str>, name: &str, code: &str) -> String {
    make_prefixed_cr_id("se", kind, namespace, name, code)
}

/// Runtime representation of an extracted finding with deterministic CR name and lifecycle metadata.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ErrorRecord {
    pub id: String,
    pub severity: ErrorSeverity,
    pub component: ErrorComponent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub resource_kind: String,
    pub resource_name: String,
    pub timestamp: String,
    pub symptom: String,
    #[serde(default)]
    pub events: Vec<ErrorEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_snippet: Option<String>,
    #[serde(default)]
    pub suggested_commands: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_seen: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurrences: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<FindingStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impact: Option<String>,
    #[serde(default)]
    pub evidence_refs: Vec<EvidenceRef>,
    #[serde(default)]
    pub related_resources: Vec<ResourceRef>,
    #[serde(default)]
    pub recommended_actions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runbook_url: Option<String>,
}

impl ErrorRecord {
    /// Convert into `SystemErrorSpec` for CRD persistence.
    pub fn to_crd_spec(&self) -> SystemErrorSpec {
        SystemErrorSpec {
            severity: self.severity,
            component: self.component,
            namespace: self.namespace.clone(),
            resource_kind: self.resource_kind.clone(),
            resource_name: self.resource_name.clone(),
            timestamp: self.timestamp.clone(),
            symptom: self.symptom.clone(),
            events: self.events.clone(),
            log_snippet: self.log_snippet.clone(),
            suggested_commands: self.suggested_commands.clone(),
            fingerprint: self.fingerprint.clone(),
            first_seen: self.first_seen.clone(),
            last_seen: self.last_seen.clone(),
            occurrences: self.occurrences,
            resolved_at: self.resolved_at.clone(),
            status: self.status,
            confidence: self.confidence,
            impact: self.impact.clone(),
            evidence_refs: self.evidence_refs.clone(),
            related_resources: self.related_resources.clone(),
            recommended_actions: self.recommended_actions.clone(),
            runbook_url: self.runbook_url.clone(),
        }
    }
}

/// Chronological event in an incident or cluster timeline.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TimelineEvent {
    pub timestamp: String,
    pub kind: String,
    pub source: String,
    pub resource: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub title: String,
    pub detail: String,
    pub severity: ErrorSeverity,
}

/// Grouped incident with deterministic RCA output.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IncidentRecord {
    pub id: String,
    pub title: String,
    pub severity: ErrorSeverity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub phase: IncidentPhase,
    #[serde(default)]
    pub root_cause_candidates: Vec<RootCauseCandidate>,
    pub confidence: i32,
    #[serde(default)]
    pub finding_refs: Vec<String>,
    #[serde(default)]
    pub related_resources: Vec<ResourceRef>,
    pub timeline_start: String,
    pub timeline_end: String,
    pub evidence_count: i32,
    #[serde(default)]
    pub recommended_actions: Vec<String>,
    #[serde(default)]
    pub suggested_checks: Vec<String>,
    #[serde(default)]
    pub alternative_hypotheses: Vec<String>,
    #[serde(default)]
    pub timeline: Vec<TimelineEvent>,
    pub fingerprint: String,
    #[serde(default)]
    pub silenced: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub silenced_until: Option<String>,
}

/// Active incident silence rule keyed by incident fingerprint.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IncidentSilence {
    pub fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incident_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub silenced_until: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub created_at: String,
}

impl IncidentRecord {
    pub fn to_crd_spec(&self) -> IncidentSpec {
        IncidentSpec {
            title: self.title.clone(),
            severity: self.severity,
            namespace: self.namespace.clone(),
            phase: self.phase,
            root_cause_candidates: self.root_cause_candidates.clone(),
            confidence: self.confidence,
            finding_refs: self.finding_refs.clone(),
            related_resources: self.related_resources.clone(),
            timeline_start: self.timeline_start.clone(),
            timeline_end: self.timeline_end.clone(),
            evidence_count: self.evidence_count,
            recommended_actions: self.recommended_actions.clone(),
            fingerprint: self.fingerprint.clone(),
        }
    }
}

/// Node in the cluster dependency topology graph.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TopologyNode {
    pub id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub name: String,
    pub healthy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_label: Option<String>,
}

/// Directed edge in the cluster dependency topology graph.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TopologyEdge {
    pub from: String,
    pub to: String,
    pub relation: String,
}

/// Cluster dependency topology graph.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TopologyGraph {
    #[serde(default)]
    pub nodes: Vec<TopologyNode>,
    #[serde(default)]
    pub edges: Vec<TopologyEdge>,
}

/// Per-resource-kind collection status for observability & partial-failure visibility.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KindCollectionStatus {
    pub kind: String,
    pub ok: bool,
    pub count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Summary of a Kubernetes node taint.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NodeTaintSummary {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub effect: String,
}

/// Node summary for Component Explorer & Overview.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeSummary {
    pub name: String,
    pub ready: bool,
    pub conditions: Vec<String>,
    pub cpu_capacity: String,
    pub memory_capacity: String,
    pub cpu_allocatable: String,
    pub memory_allocatable: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_usage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_usage: Option<String>,
    #[serde(default)]
    pub unschedulable: bool,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    #[serde(default)]
    pub taints: Vec<NodeTaintSummary>,
}

/// Pod summary for Component Explorer & RCA.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PodSummary {
    pub namespace: String,
    pub name: String,
    pub phase: String,
    pub ready: String,
    pub restarts: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    #[serde(default)]
    pub containers: Vec<String>,
    #[serde(default)]
    pub init_containers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_name: Option<String>,
    #[serde(default)]
    pub pvc_refs: Vec<String>,
    #[serde(default)]
    pub config_map_refs: Vec<String>,
    #[serde(default)]
    pub secret_refs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_usage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_usage: Option<String>,
}

/// Service summary for Component Explorer & RCA.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceSummary {
    pub namespace: String,
    pub name: String,
    pub service_type: String,
    pub cluster_ip: String,
    pub ready_endpoints: usize,
    pub healthy: bool,
    #[serde(default)]
    pub target_pods: Vec<String>,
}

/// Ingress summary for Component Explorer & RCA.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IngressSummary {
    pub namespace: String,
    pub name: String,
    pub hosts: Vec<String>,
    pub healthy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    #[serde(default)]
    pub backend_services: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_status: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_latency_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_ok: Option<bool>,
}

/// PVC summary for Component Explorer.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PvcSummary {
    pub namespace: String,
    pub name: String,
    pub phase: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<String>,
    pub healthy: bool,
}

/// Workload summary (Deployment, StatefulSet, DaemonSet, Job) for Component Explorer.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkloadSummary {
    pub kind: String,
    pub namespace: String,
    pub name: String,
    pub desired: i32,
    pub ready: i32,
    pub healthy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
}

/// Active `SystemMonitor` CR metadata & leader status exposed to the UI.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveMonitorInfo {
    pub name: String,
    pub namespace: String,
    pub namespaces: Vec<String>,
    pub scan_interval_seconds: i64,
    pub is_leader: bool,
}

/// Remediation policy exposed to UI & API.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemediationPolicy {
    pub enabled: bool,
    pub require_approval: bool,
    pub allowed_actions: Vec<RemediationAction>,
}

impl Default for RemediationPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            require_approval: true,
            allowed_actions: vec![
                RemediationAction::RestartRollout,
                RemediationAction::DeleteFailedPod,
                RemediationAction::ScaleWorkload,
                RemediationAction::RerunCollection,
                RemediationAction::RefreshLogs,
            ],
        }
    }
}

/// Runtime view of a `RemediationRun`.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemediationRecord {
    pub id: String,
    pub action: RemediationAction,
    pub target_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_namespace: Option<String>,
    pub target_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicas: Option<i32>,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incident_ref: Option<String>,
    pub approval_status: ApprovalStatus,
    pub phase: RemediationPhase,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default)]
    pub audit_log: Vec<String>,
}

/// Policy controlling infrastructure CRUD mutations and Web Pod Exec.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MutationPolicy {
    pub enabled: bool,
    pub token_configured: bool,
    pub allow_unauthenticated: bool,
    pub effective_enabled: bool,
    pub protected_namespaces: Vec<String>,
    pub exec_enabled: bool,
}

impl Default for MutationPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            token_configured: false,
            allow_unauthenticated: false,
            effective_enabled: false,
            protected_namespaces: vec![
                "kube-system".to_string(),
                "kube-public".to_string(),
                "kube-node-lease".to_string(),
                "kubeguard-system".to_string(),
            ],
            exec_enabled: false,
        }
    }
}

/// Policy controlling bounded, kill-switch-protected auto-remediation.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AutoRemediationPolicy {
    pub enabled: bool,
    pub kill_switch: bool,
    pub allowed_namespaces: Vec<String>,
    pub allowed_rules: Vec<String>,
    pub cooldown_seconds: u64,
    pub max_actions_per_hour: usize,
}

impl Default for AutoRemediationPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            kill_switch: false,
            allowed_namespaces: Vec::new(),
            allowed_rules: vec![
                "delete_evicted_pod".to_string(),
                "restart_crashloop_workload".to_string(),
            ],
            cooldown_seconds: 300,
            max_actions_per_hour: 10,
        }
    }
}

/// Audit trail record for any mutation, dry-run preview, exec, node lifecycle, or hygiene fix.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MutationAuditEntry {
    pub id: String,
    pub timestamp: String,
    pub action: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub name: String,
    pub dry_run: bool,
    pub status: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_preview: Option<String>,
}

/// Single CPU/memory time-series sample point for sparklines.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MetricSamplePoint {
    pub timestamp: String,
    pub cpu_millicores: u64,
    pub memory_bytes: u64,
}

/// Bounded in-memory metrics history snapshot exposed to the UI.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricsHistorySnapshot {
    pub nodes: HashMap<String, Vec<MetricSamplePoint>>,
    pub pods: HashMap<String, Vec<MetricSamplePoint>>,
}

/// Summary of a Deployment ReplicaSet revision for rollback.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkloadRevisionSummary {
    pub revision: i64,
    pub replica_set: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(default)]
    pub images: Vec<String>,
    pub replicas: i32,
    pub ready_replicas: i32,
    pub current: bool,
}

/// Category of a cluster hygiene / best-practice finding.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum HygieneCategory {
    Orphaned,
    BestPractice,
    Security,
}

/// Non-fatal cluster hygiene, orphaned resource, or best-practice finding.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HygieneFinding {
    pub id: String,
    pub category: HygieneCategory,
    pub severity: ErrorSeverity,
    pub resource_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub resource_name: String,
    pub issue: String,
    pub recommendation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_command: Option<String>,
}

fn default_health_score() -> i32 {
    100
}

/// Full cluster snapshot produced by each reconciliation cycle.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorSnapshot {
    pub status: SystemMonitorStatus,
    pub errors: Vec<ErrorRecord>,
    #[serde(default)]
    pub incidents: Vec<IncidentRecord>,
    #[serde(default)]
    pub topology: TopologyGraph,
    #[serde(default)]
    pub timeline: Vec<TimelineEvent>,
    pub nodes: Vec<NodeSummary>,
    pub pods: Vec<PodSummary>,
    #[serde(default)]
    pub workloads: Vec<WorkloadSummary>,
    pub services: Vec<ServiceSummary>,
    pub ingresses: Vec<IngressSummary>,
    pub pvcs: Vec<PvcSummary>,
    #[serde(default)]
    pub hygiene: Vec<HygieneFinding>,
    #[serde(default = "default_health_score")]
    pub health_score: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_monitor: Option<ActiveMonitorInfo>,
    #[serde(default)]
    pub collection_health: Vec<KindCollectionStatus>,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub metrics_available: bool,
}

impl Default for MonitorSnapshot {
    fn default() -> Self {
        Self {
            status: SystemMonitorStatus::default(),
            errors: Vec::new(),
            incidents: Vec::new(),
            topology: TopologyGraph::default(),
            timeline: Vec::new(),
            nodes: Vec::new(),
            pods: Vec::new(),
            workloads: Vec::new(),
            services: Vec::new(),
            ingresses: Vec::new(),
            pvcs: Vec::new(),
            hygiene: Vec::new(),
            health_score: 100,
            active_monitor: None,
            collection_health: Vec::new(),
            stale: false,
            metrics_available: false,
        }
    }
}
