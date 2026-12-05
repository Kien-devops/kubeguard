# KubeGuard Baseline Report (Phase 1)

Generated: 2026-12-06

## 1. Architecture Map

### Rust Modules
- `src/main.rs`: Entrypoint, tracing initialization, Kubernetes client initialization with exponential backoff retry on startup failure, `sync::spawn_monitor_loop`, Axum server bind.
- `src/lib.rs`: Library exports (`collector`, `crd`, `error`, `export`, `k8s`, `models`, `server`, `sync`).
- `src/bin/crdgen.rs`: Generates `deploy/crds/*.yaml` from `CustomResourceExt`.
- `src/crd.rs`: `SystemMonitor` (`kubeguard.io/v1alpha1`) and `SystemError` (`kubeguard.io/v1alpha1`) CRDs.
- `src/models.rs`: Runtime `ErrorRecord`, `MonitorSnapshot`, `NodeSummary`, `PodSummary`, `WorkloadSummary`, `ServiceSummary`, `IngressSummary`, `PvcSummary`, `ActiveMonitorInfo`, `make_error_id`.
- `src/collector.rs` (1331 lines): Monolithic collector fetching Events, NodeMetrics, Nodes, Pods, Deployments, StatefulSets, DaemonSets, Jobs, Services, Endpoints, Ingresses, PVCs, and Pod logs.
- `src/server.rs` (517 lines): Monolithic Axum router, `AppState`, SSE stream, JSON/Markdown export, Pod logs proxy, Events proxy, and `rust-embed` static handler.
- `src/sync.rs` (386 lines): Watchers (`Pod`, `Node`, `Event`, `SystemMonitor`), Lease leader election (`kubeguard-leader`), debounce loop, `SystemError` SSA reconciliation with partial API failure guard, `SystemMonitor.status` patching.
- `src/k8s.rs`: `init_client()` supporting in-cluster and kubeconfig.
- `src/export.rs`: Markdown report renderer (`render_markdown_report`).
- `src/error.rs`: `KubeGuardError` enum.

### API Routes (`src/server.rs`)
- `GET /healthz`
- `GET /readyz`
- `GET /api/status`
- `GET /api/errors` (`?namespace=&severity=&component=`)
- `GET /api/errors/export` (`?format=md|json&namespace=&severity=&component=`)
- `GET /api/resources`
- `GET /api/events/stream` (SSE `snapshot` event)
- `GET /api/events` (`?kind=&namespace=&name=`)
- `GET /api/pods/:namespace/:name/logs` (`?previous=&tail=&container=`)
- `GET /*` fallback (`rust-embed` `web/dist`)

### Collector Flow
1. `tokio::join!` lists 12 resource kinds/metrics concurrently without request timeouts or retries.
2. `build_event_index` indexes Events by `(kind, namespace, name)` (truncated to 5).
3. Iterates Nodes (with optional `metrics.k8s.io`), Pods (inspecting `init_container_statuses` and `container_statuses`), Deployments, StatefulSets, DaemonSets, Jobs, Services/Endpoints, Ingresses, PVCs.
4. Schedules `LogFetchTask` for Pods (only a single container per pod) with `buffer_unordered(8)`.

### CRD Reconciliation & Leader Election (`src/sync.rs`)
- `spawn_leader_election` polls/renews `coordination.k8s.io/v1` `Lease` (`kubeguard-leader`) every 5s (15s TTL).
- Watchers on `Pod`, `Node`, `Event`, `SystemMonitor` send to `mpsc::channel(16)` with 750ms debounce.
- Leader runs `reconcile_system_errors` (SSA `Patch::Apply` + delete resolved CRs unless kind is in `failed_kinds`) and `reconcile_monitor_status`.

### Frontend State Flow (`web/src/`)
- Single `App.tsx` manages `EventSource('/api/events/stream')` and `/healthz` fetch, passing `MonitorSnapshot` to `ErrorsView`, `OverviewView`, `ExplorerView`.
- No router, no TanStack Query, no Zod validation, no URL-persisted filters, no Incident/RCA/Topology/Timeline views.

### Kubernetes Deployment Flow (`deploy/`)
- `namespace.yaml`, `rbac.yaml` (read-only ClusterRole, no `secrets`, CRDs + Lease), `deployment.yaml` (non-root `65532`, `readOnlyRootFilesystem: true`, `drop: ["ALL"]`, `image: ghcr.io/kien-devops/kubeguard:latest`), `samples/systemmonitor-default.yaml`, `install.yaml`.

---

## 2. Baseline Check Results

| Check | Status | Details |
| :--- | :--- | :--- |
| `cargo fmt --check` | **FAILED** | Formatting diffs in `src/bin/crdgen.rs`, `src/collector.rs`, `src/server.rs`, `src/sync.rs`, `src/main.rs` |
| `cargo clippy --all-targets --all-features -- -D warnings` | **FAILED** | 2 errors: `clippy::if_same_then_else` (`src/collector.rs:348`), `clippy::never_loop` (`src/server.rs:341`) |
| `cargo test --color never` | **PASSED** | 13 passed, 0 failed (`phase1_tests`: 3, `phase2_tests`: 8, `phase3_tests`: 2) |
| `cd web && npm ci` | **PASSED** | Installed cleanly |
| `cd web && npx tsc --noEmit` | **PASSED** | 0 errors |
| `cd web && npm run build` | **PASSED** | Built `web/dist` (179.99 kB JS, 13.68 kB CSS) |

## 3. Environment Toolchain Status

- `cargo` / `rustc`: Available (`/Users/18vvn/.cargo/bin/cargo`)
- `node` / `npm`: Available (`/Users/18vvn/.fluxcode/runtime/node/current/bin/node`)
- `docker`: **Not installed** (`docker not found`)
- `kubectl`: **Not installed** (`kubectl not found`)
- `aws`: Installed (`/Users/18vvn/.local/bin/aws`), but **unauthenticated** (`NoCredentials: Unable to locate credentials`)

## 4. Identified Logic Bugs & Gaps

1. **Log scan single-container limitation**: `LogFetchTask` only scans `first_container` or `container_names.first()`, missing sidecar and init container logs.
2. **Previous logs**: Only fetched when `any_restarts` is true on the single selected container; fails to check per-container restart state across all containers/initContainers.
3. **No stable fingerprint or lifecycle tracking**: Missing `fingerprint`, `firstSeen`, `lastSeen`, `occurrences`, `resolvedAt`, `status` on findings/CRs.
4. **Validation gaps**: `scanIntervalSeconds`, `tailLines`, concurrency, namespace selectors, and regex patterns lack explicit validation/clamping helpers.
5. **Export format validation**: `/api/errors/export?format=invalid` silently falls back to `md` instead of returning HTTP `400`.
6. **No pagination**: `/api/errors`, `/api/events`, `/api/resources`, `/api/pods/:ns/:name/logs` lack pagination/size caps.
7. **No request timeouts or transient retries**: `kube` API calls have no per-request timeout or exponential backoff retry.
8. **No RCA, Incident grouping, Topology, Timeline, RemediationRun, or Prometheus `/metrics`**.
