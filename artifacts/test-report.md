# KubeGuard Test & Verification Report (Phase 8)

Generated: 2026-12-06

## 1. Rust Checks & Integration Tests

- `cargo fmt --check`: **PASSED** (0 diffs)
- `cargo clippy --all-targets --all-features -- -D warnings`: **PASSED** (0 warnings/errors)
- `cargo test --color never`: **PASSED** (`26 passed; 0 failed`)
  - `tests/phase1_tests.rs`: 3 passed (`system_monitor_defaults_and_crd_schema`, `healthz_returns_ok_and_readyz_returns_503_without_cluster`, `system_error_crd_schema_and_serialization`)
  - `tests/phase2_tests.rs`: 8 passed (`error_id_is_dns1123_and_bounded`, `error_id_long_names_do_not_collide`, `log_extractor_matches_default_patterns`, `markdown_export_includes_summary_events_logs_and_commands`, `api_errors_filtering_and_export_endpoints`, `inspect_pod_issue_detects_init_container_and_failed_phase`, `api_events_rejects_invalid_selector_chars`, `inspect_pod_issue_skips_fresh_container_creating`)
  - `tests/phase3_tests.rs`: 2 passed (`embedded_frontend_serves_index_html`, `unknown_api_route_returns_404`)
  - `tests/phase4_tests.rs`: 7 passed (`crd_schemas_include_incident_and_remediation_run`, `finding_tracker_deduplicates_and_tracks_lifecycle`, `monitor_spec_validation_and_normalization`, `collect_pods_schedules_all_containers_and_init_containers`, `rca_engine_correlates_pvc_pending_and_builds_topology`, `api_export_pagination_metrics_and_remediation_policy`, `retry_k8s_times_out_and_classifies_transient_errors`)
  - `tests/phase5_tests.rs`: 6 passed (`finding_tracker_prunes_expired_resolved_entries`, `sync_generation_tracking_and_spec_change_detection`, `network_collector_endpoint_slices_fallback_and_default_backend`, `pod_collector_grace_period_waiting_log_skip_and_controller_owner`, `rca_pvc_owner_grouping_node_rules_dedup_and_topology_placeholders`, `api_security_headers_export_search_remediation_validation_and_sse_shutdown`)
- `cargo run --bin crdgen`: **PASSED** (generated `systemmonitors.kubeguard.io.yaml`, `systemerrors.kubeguard.io.yaml`, `incidents.kubeguard.io.yaml`, `remediationruns.kubeguard.io.yaml`)

## 2. Frontend Checks

- `cd web && npx tsc --noEmit`: **PASSED** (0 errors)
- `cd web && npm run build`: **PASSED** (`dist/index.html` 0.49 kB, `dist/assets/index-*.css` 19.37 kB, `dist/assets/index-*.js` 425.38 kB)

## 3. Container & Cluster Tests (Live EC2 E2E)

- **Status:** **PASSED** on AWS EC2 (`<EC2_INSTANCE_ID>`, `t3.small`, `ap-southeast-2`, k3s `v1.37.3+k3s1`).
- **Commit / Image:** `743d488f84b529c2197a90363f9ec7e6d1ce6406` / `ghcr.io/kien-devops/kubeguard:sha-743d488` (`sha256:e84ead975f8fa3c44974c28ac657e4f13b85946213cab7ee0ea8de6d845fe3ac`).
- **API, Headers, Caching & Metrics:** `/healthz`, `/readyz`, `/api/status`, `/api/errors`, `/api/incidents`, `/api/incidents/:id`, `/api/topology`, `/api/timeline`, `/api/policies`, `/api/resources`, `/api/remediations`, `/metrics`, and SSE `/api/events/stream` all verified `HTTP 200`; security headers (`nosniff`, `DENY`, `same-origin`), `Cache-Control` (`no-cache` vs `immutable`), `EndpointSlice` collection, and `kubeguard_reconciliation_errors_total 0` verified.
- **Remediation Validation:** Verified `400` on blank `reason` / missing `replicas`, `201` on valid request, `403` when policy disabled, `200` on rejection, and `409 Conflict` on repeat decision.
- **Fault Injection & RCA:** `scripts/test-faults.sh` + `Deployment/unavailable-deploy` + `Ingress/broken-default-ing` (`defaultBackend`) + `Deployment/pvc-owner-deploy` (`owned-stuck-pvc`) produced 15 `SystemError` findings (15/15 unique fingerprints) and 9 `Incident` CRs with RCA confidence `88`–`95` (including 3-finding PVC owner grouping).
- **Lifecycle Cleanup & Graceful Shutdown:** Deleting `kubeguard-test` resolved all test findings (`activeErrors.total: 0`, `activeIncidents: 0`); `rollout restart` verified immediate leader lease release on SIGTERM and clean handover.
- **UI Static Assets:** `GET /`, `/assets/index-CfBmuoXZ.js`, and `/assets/index-ksTZb839.css` returned `HTTP 200` (headless browser automation not run).
- See [docs/ec2-test-report.md](../docs/ec2-test-report.md) for full details.
