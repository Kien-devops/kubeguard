# KubeGuard Test & Verification Report (Phase 8)

Generated: 2026-12-06

## 1. Rust Checks & Integration Tests

- `cargo fmt --check`: **PASSED** (0 diffs)
- `cargo clippy --all-targets --all-features -- -D warnings`: **PASSED** (0 warnings/errors)
- `cargo test --color never`: **PASSED** (`20 passed; 0 failed`)
  - `tests/phase1_tests.rs`: 3 passed (`system_monitor_defaults_and_crd_schema`, `healthz_returns_ok_and_readyz_returns_503_without_cluster`, `system_error_crd_schema_and_serialization`)
  - `tests/phase2_tests.rs`: 8 passed (`error_id_is_dns1123_and_bounded`, `error_id_long_names_do_not_collide`, `log_extractor_matches_default_patterns`, `markdown_export_includes_summary_events_logs_and_commands`, `api_errors_filtering_and_export_endpoints`, `inspect_pod_issue_detects_init_container_and_failed_phase`, `api_events_rejects_invalid_selector_chars`, `inspect_pod_issue_skips_fresh_container_creating`)
  - `tests/phase3_tests.rs`: 2 passed (`embedded_frontend_serves_index_html`, `unknown_api_route_returns_404`)
  - `tests/phase4_tests.rs`: 7 passed (`crd_schemas_include_incident_and_remediation_run`, `finding_tracker_deduplicates_and_tracks_lifecycle`, `monitor_spec_validation_and_normalization`, `collect_pods_schedules_all_containers_and_init_containers`, `rca_engine_correlates_pvc_pending_and_builds_topology`, `api_export_pagination_metrics_and_remediation_policy`, `retry_k8s_times_out_and_classifies_transient_errors`)
- `cargo run --bin crdgen`: **PASSED** (generated `systemmonitors.kubeguard.io.yaml`, `systemerrors.kubeguard.io.yaml`, `incidents.kubeguard.io.yaml`, `remediationruns.kubeguard.io.yaml`)

## 2. Frontend Checks

- `cd web && npx tsc --noEmit`: **PASSED** (0 errors)
- `cd web && npm run build`: **PASSED** (`dist/index.html` 0.49 kB, `dist/assets/index-*.css` 19.37 kB, `dist/assets/index-*.js` 425.00 kB)

## 3. Container & Cluster Tests (Phases 9–12)

- **Not executed** in this environment (`docker not found`, `kubectl not found`, `aws` CLI has `NoCredentials`). See `docs/ec2-test-report.md`.
