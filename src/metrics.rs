use std::{
    collections::BTreeMap,
    fmt::Write,
    sync::{
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
        Arc, RwLock,
    },
};

/// Lightweight in-memory Prometheus metrics registry.
#[derive(Clone, Default)]
pub struct MetricsRegistry {
    pub last_scan_duration_ms: Arc<AtomicU64>,
    pub scan_count: Arc<AtomicU64>,
    pub k8s_api_requests_total: Arc<AtomicU64>,
    pub k8s_api_errors_total: Arc<AtomicU64>,
    pub log_scans_total: Arc<AtomicU64>,
    pub active_findings: Arc<AtomicI64>,
    pub active_incidents: Arc<AtomicI64>,
    pub reconciliation_errors_total: Arc<AtomicU64>,
    pub is_leader: Arc<AtomicBool>,
    pub sse_clients: Arc<AtomicI64>,
    pub snapshot_stale: Arc<AtomicBool>,
    pub kind_status: Arc<RwLock<BTreeMap<String, bool>>>,
}

impl MetricsRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_kind_status(&self, kind: &str, ok: bool) {
        if let Ok(mut map) = self.kind_status.write() {
            map.insert(kind.to_string(), ok);
        }
    }

    pub fn render_prometheus(&self) -> String {
        let mut out = String::new();

        let _ = writeln!(
            out,
            "# HELP kubeguard_scan_duration_seconds Duration of the last cluster scan in seconds"
        );
        let _ = writeln!(out, "# TYPE kubeguard_scan_duration_seconds gauge");
        let _ = writeln!(
            out,
            "kubeguard_scan_duration_seconds {:.3}",
            self.last_scan_duration_ms.load(Ordering::Relaxed) as f64 / 1000.0
        );

        let _ = writeln!(
            out,
            "# HELP kubeguard_scans_total Total number of cluster scans executed"
        );
        let _ = writeln!(out, "# TYPE kubeguard_scans_total counter");
        let _ = writeln!(
            out,
            "kubeguard_scans_total {}",
            self.scan_count.load(Ordering::Relaxed)
        );

        let _ = writeln!(out, "# HELP kubeguard_k8s_api_requests_total Total Kubernetes API requests made by collectors");
        let _ = writeln!(out, "# TYPE kubeguard_k8s_api_requests_total counter");
        let _ = writeln!(
            out,
            "kubeguard_k8s_api_requests_total {}",
            self.k8s_api_requests_total.load(Ordering::Relaxed)
        );

        let _ = writeln!(
            out,
            "# HELP kubeguard_k8s_api_errors_total Total failed Kubernetes API requests"
        );
        let _ = writeln!(out, "# TYPE kubeguard_k8s_api_errors_total counter");
        let _ = writeln!(
            out,
            "kubeguard_k8s_api_errors_total {}",
            self.k8s_api_errors_total.load(Ordering::Relaxed)
        );

        let _ = writeln!(
            out,
            "# HELP kubeguard_log_scans_total Total container log scans executed"
        );
        let _ = writeln!(out, "# TYPE kubeguard_log_scans_total counter");
        let _ = writeln!(
            out,
            "kubeguard_log_scans_total {}",
            self.log_scans_total.load(Ordering::Relaxed)
        );

        let _ = writeln!(
            out,
            "# HELP kubeguard_active_findings Number of active findings in latest snapshot"
        );
        let _ = writeln!(out, "# TYPE kubeguard_active_findings gauge");
        let _ = writeln!(
            out,
            "kubeguard_active_findings {}",
            self.active_findings.load(Ordering::Relaxed)
        );

        let _ = writeln!(
            out,
            "# HELP kubeguard_active_incidents Number of active incidents in latest snapshot"
        );
        let _ = writeln!(out, "# TYPE kubeguard_active_incidents gauge");
        let _ = writeln!(
            out,
            "kubeguard_active_incidents {}",
            self.active_incidents.load(Ordering::Relaxed)
        );

        let _ = writeln!(
            out,
            "# HELP kubeguard_reconciliation_errors_total Total CRD reconciliation errors"
        );
        let _ = writeln!(out, "# TYPE kubeguard_reconciliation_errors_total counter");
        let _ = writeln!(
            out,
            "kubeguard_reconciliation_errors_total {}",
            self.reconciliation_errors_total.load(Ordering::Relaxed)
        );

        let _ = writeln!(out, "# HELP kubeguard_is_leader Whether this replica currently holds the leader lease (1/0)");
        let _ = writeln!(out, "# TYPE kubeguard_is_leader gauge");
        let _ = writeln!(
            out,
            "kubeguard_is_leader {}",
            i32::from(self.is_leader.load(Ordering::Relaxed))
        );

        let _ = writeln!(
            out,
            "# HELP kubeguard_sse_clients Active SSE client connections"
        );
        let _ = writeln!(out, "# TYPE kubeguard_sse_clients gauge");
        let _ = writeln!(
            out,
            "kubeguard_sse_clients {}",
            self.sse_clients.load(Ordering::Relaxed)
        );

        let _ = writeln!(out, "# HELP kubeguard_snapshot_stale Whether the latest snapshot had partial collection failures (1/0)");
        let _ = writeln!(out, "# TYPE kubeguard_snapshot_stale gauge");
        let _ = writeln!(
            out,
            "kubeguard_snapshot_stale {}",
            i32::from(self.snapshot_stale.load(Ordering::Relaxed))
        );

        let _ = writeln!(out, "# HELP kubeguard_collection_kind_ok Collection status per Kubernetes resource kind (1=ok, 0=failed)");
        let _ = writeln!(out, "# TYPE kubeguard_collection_kind_ok gauge");
        if let Ok(map) = self.kind_status.read() {
            for (kind, ok) in map.iter() {
                let _ = writeln!(
                    out,
                    "kubeguard_collection_kind_ok{{kind=\"{kind}\"}} {}",
                    i32::from(*ok)
                );
            }
        }

        out
    }
}
