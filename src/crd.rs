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

    /// Number of trailing log lines to inspect per container.
    #[serde(default = "default_tail_lines")]
    pub tail_lines: i64,

    /// Regular expression patterns matched against container logs to extract errors.
    #[serde(default = "default_log_patterns")]
    pub patterns: Vec<String>,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            fetch_previous_logs: default_fetch_previous_logs(),
            tail_lines: default_tail_lines(),
            patterns: default_log_patterns(),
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

    /// Periodic reconciliation interval in seconds.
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
    pub last_updated: Option<String>,
}

/// Severity level of an extracted `SystemError`.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub enum ErrorSeverity {
    Critical,
    Warning,
}

/// High-level Kubernetes subsystem where an error originated.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub enum ErrorComponent {
    ControlPlane,
    Node,
    Workload,
    Pod,
    Network,
    Storage,
    Logs,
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

/// Spec for the `SystemError` custom resource representing an active cluster error.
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
}
