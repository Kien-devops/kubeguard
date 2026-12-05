use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Default log error patterns used when `logConfig.patterns` is omitted.
pub fn default_log_patterns() -> Vec<String> {
    vec![
        r"(?i)\bpanic\b".to_string(),
        r"(?i)\bOOM\b|Out of memory".to_string(),
        r"(?i)\bException\b".to_string(),
        r"(?i)\bFatal\b".to_string(),
        r"ECONNREFUSED".to_string(),
        r"HTTP[/ ]+5\d\d".to_string(),
        r"(?i)\btimeout\b|timed out".to_string(),
    ]
}

fn default_namespaces() -> Vec<String> {
    vec!["*".to_string()]
}

fn default_fetch_previous_logs() -> bool {
    true
}

fn default_tail_lines() -> i64 {
    100
}

fn default_scan_interval_seconds() -> i64 {
    30
}

/// Log extraction configuration for `SystemMonitor`.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LogConfig {
    /// Fetch `--previous` container logs when a container has restarted or crashed.
    #[serde(default = "default_fetch_previous_logs")]
    pub fetch_previous_logs: bool,

    /// Number of trailing log lines to inspect per container (1..=2000).
    #[serde(default = "default_tail_lines")]
    pub tail_lines: i64,

    /// Regular expression patterns matched against container logs to extract errors.
    #[serde(default = "default_log_patterns")]
    pub patterns: Vec<String>,

    /// Bounded concurrency for log fetching (1..=32, default 8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concurrency: Option<i32>,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            fetch_previous_logs: default_fetch_previous_logs(),
            tail_lines: default_tail_lines(),
            patterns: default_log_patterns(),
            concurrency: None,
        }
    }
}

/// Spec for the `SystemMonitor` custom resource.
#[derive(CustomResource, Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[kube(
    group = "kubeguard.io",
    version = "v1alpha1",
    kind = "SystemMonitor",
    namespaced,
    status = "SystemMonitorStatus",
    shortname = "sm",
    printcolumn = r#"{"name":"Namespaces","type":"string","jsonPath":".spec.namespaces"}"#,
    printcolumn = r#"{"name":"Critical","type":"integer","jsonPath":".status.activeErrors.critical"}"#,
    printcolumn = r#"{"name":"Warning","type":"integer","jsonPath":".status.activeErrors.warning"}"#,
    printcolumn = r#"{"name":"Updated","type":"string","jsonPath":".status.lastUpdated"}"#
)]
#[serde(rename_all = "camelCase")]
pub struct SystemMonitorSpec {
    /// Namespaces to monitor. `["*"]` monitors all namespaces in the cluster.
    #[serde(default = "default_namespaces")]
    pub namespaces: Vec<String>,

    /// Container log extraction configuration.
    #[serde(default)]
    pub log_config: LogConfig,

    /// Periodic reconciliation interval in seconds (5..=3600).
    #[serde(default = "default_scan_interval_seconds")]
    pub scan_interval_seconds: i64,
}

impl Default for SystemMonitorSpec {
    fn default() -> Self {
        Self {
            namespaces: default_namespaces(),
            log_config: LogConfig::default(),
            scan_interval_seconds: default_scan_interval_seconds(),
        }
    }
}

/// Healthy vs unhealthy counts for a Kubernetes resource category.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ResourceHealthCount {
    pub healthy: i32,
    pub unhealthy: i32,
}

/// Active error counts grouped by severity.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ErrorSummaryCount {
    pub critical: i32,
    pub warning: i32,
    pub total: i32,
}

/// Observed cluster health summary stored on `SystemMonitor.status`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SystemMonitorStatus {
    pub nodes: ResourceHealthCount,
    pub pods: ResourceHealthCount,
    pub services: ResourceHealthCount,
    pub pvcs: ResourceHealthCount,
    pub active_errors: ErrorSummaryCount,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_incidents: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale_snapshot: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_updated: Option<String>,
}

/// Severity level of an extracted `SystemError` or `Incident`.
#[derive(
    Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, PartialOrd, Ord,
)]
pub enum ErrorSeverity {
    Critical,
    Warning,
}

/// High-level Kubernetes subsystem where an error originated.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, Hash)]
pub enum ErrorComponent {
    ControlPlane,
    Node,
    Workload,
    Pod,
    Network,
    Storage,
    Logs,
}

/// Lifecycle state of a finding (`SystemError`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub enum FindingStatus {
    #[default]
    Active,
    Resolved,
    Suppressed,
}

/// Condensed Kubernetes Event attached to a `SystemError`.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ErrorEvent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_type: Option<String>,
    pub reason: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<String>,
}

/// Reference to a Kubernetes resource related to a finding or incident.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct ResourceRef {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

/// Reference to supporting diagnostic evidence (Event, Log, Metric, Condition).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceRef {
    pub kind: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
}

/// Spec for the `SystemError` custom resource representing an active or tracked cluster error.
#[derive(CustomResource, Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[kube(
    group = "kubeguard.io",
    version = "v1alpha1",
    kind = "SystemError",
    namespaced,
    shortname = "se",
    printcolumn = r#"{"name":"Severity","type":"string","jsonPath":".spec.severity"}"#,
    printcolumn = r#"{"name":"Component","type":"string","jsonPath":".spec.component"}"#,
    printcolumn = r#"{"name":"Kind","type":"string","jsonPath":".spec.resourceKind"}"#,
    printcolumn = r#"{"name":"Resource","type":"string","jsonPath":".spec.resourceName"}"#,
    printcolumn = r#"{"name":"Status","type":"string","jsonPath":".spec.status"}"#,
    printcolumn = r#"{"name":"Symptom","type":"string","jsonPath":".spec.symptom"}"#
)]
#[serde(rename_all = "camelCase")]
pub struct SystemErrorSpec {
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

/// Phase of a grouped `Incident`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub enum IncidentPhase {
    #[default]
    Open,
    Investigating,
    Mitigated,
    Resolved,
}

/// A deterministic root-cause candidate produced by the RCA engine.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RootCauseCandidate {
    pub rule_id: String,
    pub summary: String,
    pub explanation: String,
    /// Confidence score 0..=100.
    pub confidence: i32,
    #[serde(default)]
    pub evidence: Vec<String>,
}

/// Spec for the `Incident` custom resource grouping related findings and RCA output.
#[derive(CustomResource, Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[kube(
    group = "kubeguard.io",
    version = "v1alpha1",
    kind = "Incident",
    namespaced,
    shortname = "inc",
    printcolumn = r#"{"name":"Severity","type":"string","jsonPath":".spec.severity"}"#,
    printcolumn = r#"{"name":"Phase","type":"string","jsonPath":".spec.phase"}"#,
    printcolumn = r#"{"name":"Confidence","type":"integer","jsonPath":".spec.confidence"}"#,
    printcolumn = r#"{"name":"Title","type":"string","jsonPath":".spec.title"}"#
)]
#[serde(rename_all = "camelCase")]
pub struct IncidentSpec {
    pub title: String,
    pub severity: ErrorSeverity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    #[serde(default)]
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
    pub fingerprint: String,
}

/// Allowed safe remediation action types.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub enum RemediationAction {
    RestartRollout,
    DeleteFailedPod,
    ScaleWorkload,
    RerunCollection,
    RefreshLogs,
}

/// Approval state for a `RemediationRun`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub enum ApprovalStatus {
    #[default]
    Pending,
    Approved,
    Rejected,
}

/// Execution phase for a `RemediationRun`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub enum RemediationPhase {
    #[default]
    PendingApproval,
    Disabled,
    Approved,
    Executing,
    Succeeded,
    Failed,
    Rejected,
}

/// Spec for the `RemediationRun` custom resource. Disabled by default and requires explicit approval.
#[derive(CustomResource, Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[kube(
    group = "kubeguard.io",
    version = "v1alpha1",
    kind = "RemediationRun",
    namespaced,
    status = "RemediationRunStatus",
    shortname = "rem",
    printcolumn = r#"{"name":"Action","type":"string","jsonPath":".spec.action"}"#,
    printcolumn = r#"{"name":"Target","type":"string","jsonPath":".spec.targetName"}"#,
    printcolumn = r#"{"name":"Approval","type":"string","jsonPath":".spec.approvalStatus"}"#,
    printcolumn = r#"{"name":"Phase","type":"string","jsonPath":".status.phase"}"#
)]
#[serde(rename_all = "camelCase")]
pub struct RemediationRunSpec {
    /// Remediation execution is disabled unless explicitly enabled by policy.
    #[serde(default)]
    pub enabled: bool,
    /// Requires explicit human/policy approval before any mutation is executed.
    #[serde(default = "default_fetch_previous_logs")]
    pub approval_required: bool,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_by: Option<String>,
    #[serde(default)]
    pub approval_status: ApprovalStatus,
}

/// Status for `RemediationRun`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemediationRunStatus {
    #[serde(default)]
    pub phase: RemediationPhase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default)]
    pub audit_log: Vec<String>,
}
