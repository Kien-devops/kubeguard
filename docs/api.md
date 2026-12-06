# KubeGuard HTTP API Reference

## Health & Observability
- `GET /healthz`: Liveness probe returning `{ status, version, k8sConnected, cluster, error }`.
- `GET /readyz`: Readiness probe checking live `apiserver_version()` (returns `503` if disconnected).
- `GET /metrics`: Prometheus text exposition metrics (`kubeguard_scan_duration_seconds`, `kubeguard_scans_total`, `kubeguard_k8s_api_requests_total`, `kubeguard_k8s_api_errors_total`, `kubeguard_log_scans_total`, `kubeguard_active_findings`, `kubeguard_active_incidents`, `kubeguard_reconciliation_errors_total`, `kubeguard_is_leader`, `kubeguard_sse_clients`, `kubeguard_snapshot_stale`, `kubeguard_collection_kind_ok`).

## Cluster Status & Policies
- `GET /api/status`: Cluster connection info, `SystemMonitorStatus`, `activeMonitor`, `collectionHealth`, `stale`, `metricsAvailable`.
- `GET /api/policies`: Active `RemediationPolicy` (disabled by default, requires approval) and `activeMonitor`.

## Findings, Incidents & Export
- `GET /api/errors`: Filtered & paginated `ErrorRecord[]` (`?namespace=&severity=&component=&search=&offset=&limit=`). Returns `X-Total-Count` header.
- `GET /api/errors/export`: Export filtered findings (`?format=md|json&namespace=&severity=&component=&search=`). Returns `400 Bad Request` for unsupported formats.
- `GET /api/incidents`: Filtered & paginated `IncidentRecord[]` (`?namespace=&severity=&offset=&limit=`). Returns `X-Total-Count` header.
- `GET /api/incidents/:id`: Detailed `IncidentRecord` including RCA candidates, timeline, and suggested checks.

## Resources, Topology, Events & Logs
- `GET /api/resources`: Full `MonitorSnapshot` (supports optional `?offset=&limit=`).
- `GET /api/topology`: Dependency `TopologyGraph` (`{ nodes, edges }`).
- `GET /api/events`: Validated Kubernetes Events (`?kind=&namespace=&name=&offset=&limit=`). Rejects invalid selector characters with `400`.
- `GET /api/events/stream`: Server-Sent Events (`event: snapshot`) streaming initial snapshot and live updates.
- `GET /api/timeline`: Chronological `TimelineEvent[]` (`?namespace=&offset=&limit=`).
- `GET /api/pods/:namespace/:name/logs`: Bounded container logs (`?container=&previous=&tail=&offset=&limit=`, max 2000 lines / 256 KiB).

## Remediation (Policy-Gated)
- `GET /api/remediations`: List `RemediationRecord[]`.
- `POST /api/remediations`: Request a `RemediationRun` (`RestartRollout`, `DeleteFailedPod`, `ScaleWorkload`, `RerunCollection`, `RefreshLogs`).
- `POST /api/remediations/:id/approve`: Approve or reject a remediation request. Returns `403 Forbidden` when remediation execution is disabled by policy.
