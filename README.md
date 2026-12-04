# KubeGuard

**KubeGuard** is a Kubernetes System Monitor & Error Extractor written in Rust (`kube-rs` + `axum` + `rust-embed`) with an embedded React/TypeScript/Tailwind Web UI. It runs both **locally via `kubeconfig`** and **in-cluster** using a single installation manifest.

Instead of sifting through `kubectl get`, `describe`, `events`, and `--previous` logs across namespaces, KubeGuard continuously watches cluster state, extracts actionable diagnostics into `SystemError` Custom Resources, and streams live snapshots to a zero-dependency Web UI.

---

## Architecture

```mermaid
flowchart LR
  K8s["Kubernetes API Server<br/>(Nodes, Pods, Workloads, Network, PVCs, Events)"] --> Watch["kube-rs Watchers &<br/>Concurrent Collector"]
  Watch --> Lease["Lease Leader Election<br/>(kubeguard-leader)"]
  Lease -->|Leader| CRDs["Reconcile CRDs<br/>SystemError + SystemMonitor.status"]
  Watch --> State["Shared Arc Snapshot"]
  State --> SSE["Axum HTTP + SSE<br/>(/api/events/stream, /api/errors, /api/resources)"]
  SSE --> UI["Embedded React Web UI<br/>(Errors, Overview, Explorer)"]
```

---

## Custom Resource Definitions (`kubeguard.io/v1alpha1`)

KubeGuard ships two namespaced CRDs under `kubeguard.io/v1alpha1`:

### 1. `SystemMonitor` (`sm`)
Configures what KubeGuard watches and stores cluster-wide health summaries in `.status`.
- **Single Active CR:** If multiple `SystemMonitor` CRs exist, KubeGuard deterministically selects `cluster-default` in `KUBEGUARD_NAMESPACE` (or the oldest CR) and updates its `.status`.
- **Configurable Scope & Log Extraction:**
  - `spec.namespaces`: `["*"]` for cluster-wide monitoring, or an explicit list of namespaces (Control Plane pods in `kube-system` are always monitored).
  - `spec.scanIntervalSeconds`: periodic reconciliation interval (default `30`).
  - `spec.logConfig`: `fetchPreviousLogs`, `tailLines`, and regex `patterns` (`panic`, `OOM`, `Exception`, `Fatal`, `ECONNREFUSED`, `HTTP 5xx`, `timeout`).

```bash
kubectl get systemmonitors -A
# NAMESPACE          NAME              NAMESPACES   CRITICAL   WARNING   UPDATED
# kubeguard-system   cluster-default   ["*"]        0          0         2026-12-04T09:00:00Z
```

diff### 2. `SystemError` (`se`)
Represents an active cluster fault persisted as a Kubernetes CR with deterministic DNS-1123 naming (collision-safe FNV-1a hash suffix for long names) and automatic cleanup once resolved.
- **Fault Coverage:**
  - **Control Plane & Pods:** `CrashLoopBackOff`, `ImagePullBackOff`, `ErrImagePull`, `CreateContainerConfigError`, `OOMKilled`, `Evicted`, `Failed` phases, `initContainers`, multi-container aggregation, probe `Unhealthy` events, and `Pending` (with a 45s grace period for normal `ContainerCreating`).
  - **Nodes:** `NotReady`, `MemoryPressure`, `DiskPressure`, `PIDPressure` (+ optional `metrics.k8s.io` CPU/memory usage).
  - **Workloads:** `Deployment`, `StatefulSet`, `DaemonSet`, and `Job` unavailability/failures.
  - **Network & Storage:** `Service` with 0 Ready Endpoints, `Ingress` missing/broken Service backend or port, and `PVC` non-`Bound` phases.
  - **App Logs:** Bounded-concurrency log scanning on `Running` pods + `--previous` crash logs.
- **Partial API Failure Guard:** If listing a resource kind fails transiently, existing `SystemError` CRs for that kind are preserved instead of prematurely deleted.

```bash
kubectl get systemerrors -A
# NAMESPACE   NAME                                         SEVERITY   COMPONENT   KIND   RESOURCE               SYMPTOM
# default     se-pod-default-kubeguard-fault-demo-status   Warning    Pod         Pod    kubeguard-fault-demo   app: Container terminated with exit code 1 (Error)
```

---

## Key Features

- **Least-Privilege RBAC & Hardened Runtime:** Read-only `ClusterRole` (`get`, `list`, `watch`) on core, workload, networking, and optional `metrics.k8s.io` resources, plus `coordination.k8s.io/leases` for HA leader election. **Zero `secrets` access.** Runs non-root (`65532`) with `readOnlyRootFilesystem: true`.
- **3 Ways to Extract Errors Immediately:**
  1. **Embedded Web UI:**
     - **All System Errors:** Realtime SSE stream, search & filters (namespace, component, severity), attached K8s events, ANSI-cleaned log snippets, suggested `kubectl` commands, HTTP-safe Copy Markdown, and Export `.md` / `.json`.
     - **System Overview:** Health cards for Control Plane, Nodes, Pods, Workloads, Services & Ingress, PVCs, and App Logs, plus active `SystemMonitor` CR & Leader badge.
     - **Component Explorer:** Live tables for Nodes, Pods (with multi-container log selector & `--previous` toggle), Workloads, Services & Ingress, and PVCs.
  2. **CRD / CLI:** `kubectl get systemerrors -A` or `kubectl get se <name> -n <ns> -o yaml`.
  3. **HTTP API:** `GET /healthz`, `GET /readyz`, `GET /api/status`, `GET /api/errors`, `GET /api/errors/export?format=md|json`, `GET /api/resources`, `GET /api/events/stream` (SSE), `GET /api/events`, and `GET /api/pods/:namespace/:name/logs`.

---

## Quick Start (Local via `kubeconfig`)

```bash
# Build embedded frontend (if modified)
cd web && npm install && npm run build && cd ..

# Run KubeGuard against your active kubeconfig context
cargo run --bin kubeguard
# Open http://localhost:8080
```

## Quick Start (In-Cluster)

```bash
kubectl apply -f deploy/install.yaml || true
kubectl wait --for=condition=Established crd/systemmonitors.kubeguard.io --timeout=60s
kubectl apply -f deploy/install.yaml

kubectl -n kubeguard-system port-forward svc/kubeguard 8080:80
```

## Deploying a Test Cluster on AWS EC2

For testing new builds on a fresh single-node `k3s` cluster on AWS EC2 (Free Tier), see [docs/ec2-test-cluster.md](docs/ec2-test-cluster.md).

## Regenerating CRDs & Building Container

```bash
# Regenerate CRD YAMLs in deploy/crds/
cargo run --bin crdgen

# Build multi-stage distroless image
docker build -t kubeguard:v0.1.0 .
```

## Fault Injection Test

```bash
chmod +x scripts/test-faults.sh
./scripts/test-faults.sh
# Cleanup:
./scripts/test-faults.sh --cleanup
```
