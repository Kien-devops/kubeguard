use serde::{Deserialize, Serialize};

use crate::crd::{ErrorComponent, ErrorEvent, ErrorSeverity, SystemErrorSpec, SystemMonitorStatus};

/// Runtime representation of an extracted error with a deterministic Kubernetes CR name.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ErrorRecord {
    /// Deterministic DNS-1123 name used for the corresponding `SystemError` CR.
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
}

impl ErrorRecord {
    /// Convert into `SystemErrorSpec` for CRD persistence.
    pub fn to_crd_spec(&self) -> SystemErrorSpec {
        SystemErrorSpec {
            severity: self.severity.clone(),
            component: self.component.clone(),
            namespace: self.namespace.clone(),
            resource_kind: self.resource_kind.clone(),
            resource_name: self.resource_name.clone(),
            timestamp: self.timestamp.clone(),
            symptom: self.symptom.clone(),
            events: self.events.clone(),
            log_snippet: self.log_snippet.clone(),
            suggested_commands: self.suggested_commands.clone(),
        }
    }
}

/// Deterministic, DNS-1123 compliant name (<= 63 chars) for a `SystemError` CR.
pub fn make_error_id(kind: &str, namespace: Option<&str>, name: &str, code: &str) -> String {
    let raw = match namespace {
        Some(ns) if !ns.is_empty() => format!("se-{kind}-{ns}-{name}-{code}"),
        _ => format!("se-{kind}-cluster-{name}-{code}"),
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
        // Append a deterministic 8-char hex hash suffix when truncating to avoid CR name collisions.
        let mut hash: u64 = 0xcbf29ce484222325;
        for b in raw.as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        let folded = ((hash >> 32) ^ hash) as u32;
        let prefix = trimmed[..54].trim_end_matches('-');
        if prefix.is_empty() {
            format!("se-{folded:08x}")
        } else {
            format!("{prefix}-{folded:08x}")
        }
    }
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
}

/// Pod summary for Component Explorer.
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
}

/// Service summary for Component Explorer.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceSummary {
    pub namespace: String,
    pub name: String,
    pub service_type: String,
    pub cluster_ip: String,
    pub ready_endpoints: usize,
    pub healthy: bool,
}

/// Ingress summary for Component Explorer.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IngressSummary {
    pub namespace: String,
    pub name: String,
    pub hosts: Vec<String>,
    pub healthy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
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

/// Full cluster snapshot produced by each reconciliation cycle.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorSnapshot {
    pub status: SystemMonitorStatus,
    pub errors: Vec<ErrorRecord>,
    pub nodes: Vec<NodeSummary>,
    pub pods: Vec<PodSummary>,
    #[serde(default)]
    pub workloads: Vec<WorkloadSummary>,
    pub services: Vec<ServiceSummary>,
    pub ingresses: Vec<IngressSummary>,
    pub pvcs: Vec<PvcSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_monitor: Option<ActiveMonitorInfo>,
}
