# KubeGuard

**KubeGuard** is a Kubernetes System Monitor & Error Extractor written in Rust (`kube-rs` + `axum` + `rust-embed`) with an embedded React/TypeScript/Tailwind Web UI. It runs both **locally via `kubeconfig`** and **in-cluster** using a single installation manifest.

## Features
- **CRDs (`kubeguard.io/v1alpha1`):**
  - `SystemMonitor` (`sm`): configures monitored namespaces (`["*"]` for all) and log extraction (`fetchPreviousLogs`, `tailLines`, regex error patterns), and stores cluster health summaries in `.status`.
  - `SystemError` (`se`): active cluster errors persisted as Kubernetes Custom Resources (`kubectl get systemerrors -A`) and automatically deleted once resolved.
- **Least-Privilege RBAC:** Read-only `ClusterRole` (`get`, `list`, `watch`) on nodes, pods, `pods/log`, events, workloads, services, endpoints/endpointslices, ingresses, PVCs, and optional `metrics.k8s.io`. **Zero `secrets` access.**
- **3 Ways to Extract Errors Immediately:**
  1. **Embedded Web UI:** System Overview, All System Errors (realtime SSE, Copy Markdown, Export MD/JSON), and Component Explorer (with live/`--previous` pod log tailing).
  2. **CRD / CLI:** `kubectl get systemerrors -A` or `kubectl get systemerror <name> -n <ns> -o yaml`.
  3. **HTTP API:** `GET /api/errors` and `GET /api/errors/export?format=md|json`.

## Quick Start (Local via `kubeconfig`)
```bash
# Build frontend (if modified)
cd web && npm install && npm run build && cd ..

# Run KubeGuard against your active kubeconfig context
cargo run --bin kubeguard
# Open http://localhost:8080
```

## Quick Start (In-Cluster)
```bash
kubectl apply -f deploy/install.yaml
kubectl -n kubeguard-system port-forward svc/kubeguard 8080:80
```

## Regenerating CRDs & Building Container
```bash
# Regenerate CRD YAMLs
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
