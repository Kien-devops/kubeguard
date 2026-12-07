# KubeGuard

**KubeGuard** is a Kubernetes health monitoring, incident correlation, and deterministic root-cause analysis (RCA) platform written in Rust (`kube-rs` + `axum` + `rust-embed`) with an embedded React/TypeScript/Tailwind Operations Console.

---

## Architecture

```mermaid
flowchart LR
  K8s["Kubernetes API Server<br/>(Nodes, Pods, Workloads, Network, PVCs, Events)"] --> Collectors["Modular Collectors<br/>(Timeout + Retry + Bounded Concurrency)"]
  Collectors --> Lifecycle["FindingTracker<br/>(Fingerprint, Dedup, Lifecycle)"]
  Lifecycle --> RCA["Deterministic RCA Engine<br/>(Incident Grouping, Topology, Timeline)"]
  RCA --> Lease["Lease Leader Election<br/>(kubeguard-leader)"]
  Lease -->|Leader| CRDs["Reconcile CRDs<br/>SystemError + Incident + SystemMonitor.status"]
  RCA --> State["Shared Arc Snapshot + /metrics"]
  State --> SSE["Axum HTTP + SSE<br/>(/api/incidents, /api/errors, /api/topology)"]
  SSE --> UI["Embedded React Operations Console"]
```

See [docs/architecture.md](docs/architecture.md), [docs/rca-engine.md](docs/rca-engine.md), and [docs/api.md](docs/api.md).

---

## Custom Resource Definitions (`kubeguard.io/v1alpha1`)

1. **`SystemMonitor` (`sm`)**: Configures watched namespaces, `scanIntervalSeconds` (5–3600s), and `logConfig` (`fetchPreviousLogs`, `tailLines`, `concurrency`, regex `patterns`).
2. **`SystemError` (`se`)**: Individual cluster finding with deterministic DNS-1123 naming, stable `fingerprint`, `firstSeen`, `lastSeen`, `occurrences`, `resolvedAt`, `status`, `confidence`, `evidenceRefs`, and `relatedResources`.
3. **`Incident` (`inc`)**: Groups related findings by causal ownership, storing ranked `rootCauseCandidates`, `confidence`, `findingRefs`, `timelineStart`/`End`, and `recommendedActions`.
4. **`RemediationRun` (`rem`)**: Policy-gated safe remediation requests (`RestartRollout`, `DeleteFailedPod`, `ScaleWorkload`, `RerunCollection`, `RefreshLogs`). **Disabled by default** and requires explicit approval.

---

## Key Features

- **Deterministic RCA & Dependency Topology:** Correlates Workload → ReplicaSet → Pod → Node / PVC / ConfigMap / Secret (metadata-only) and Service / Ingress routes with 14 causal rules (including OOMKilled, CoreDNS, and Ephemeral Storage pressure).
- **Cluster Hygiene & Health Score:** Scans orphaned PVCs, Services, ConfigMaps, stale Jobs, missing resource limits, `:latest` tags, and privileged containers, scoring cluster health 0–100 (`/api/hygiene` & Hygiene UI).
- **Enriched Notifications:** Optional Telegram, Discord, Slack, and generic Webhook alerts with cooldown deduplication and recovery notifications (`KUBEGUARD_TELEGRAM_*`, `KUBEGUARD_DISCORD_WEBHOOK_URL`, `KUBEGUARD_SLACK_WEBHOOK_URL`).
- **Live Log Streaming & Interactive Topology:** SSE pod log tailing (`/api/pods/:ns/:name/logs/stream`), interactive SVG blast-radius topology, `Cmd+K` command palette, and 1-click `kubectl` command copy.
- **On-Demand AI Explain & Built-in MCP Server:** Optional BYOK/Ollama RCA explanation (`POST /api/incidents/:id/explain` with secret/IP redaction) and read-only stdio MCP server (`kubeguard mcp`).
- **Opt-In Safe Remediation & Optional Bearer Auth:** Read-only by default (`deploy/rbac.yaml`); apply `deploy/overlays/personal` + `KUBEGUARD_REMEDIATION_ENABLED=true` for real rollout restarts/pod cleanup/scaling, and set `KUBEGUARD_API_TOKEN` when exposing publicly.
- **All-Container & `--previous` Log Scanning:** Inspects all containers and `initContainers` with bounded concurrency, ANSI stripping, and byte caps.
- **Least-Privilege RBAC & Hardened Runtime:** Zero `secrets` access, non-root (`65532`), `readOnlyRootFilesystem: true`, `capabilities.drop: ["ALL"]`.
- **Observability:** Prometheus `/metrics` endpoint and structured audit logs for leader transitions, CR reconciliation, RCA generation, and remediation approvals.
- **Headlamp-Inspired Operations Console:** Overview, Incidents (with Incident Detail RCA/Timeline/Topology/AI Explain), Findings, Hygiene, Workloads, Nodes, Network, Storage, Logs (with Live Follow), Interactive Topology, Changes, Policies, and Settings with dark/light mode, URL-persisted filters, Zod validation, and virtualized tables.

---

## Quick Start

```bash
# Build embedded frontend
cd web && npm ci && npm run build && cd ..

# Run KubeGuard against active kubeconfig
cargo run --bin kubeguard

# Regenerate CRD YAMLs in deploy/crds/
cargo run --bin crdgen
```

## In-Cluster Installation

```bash
kubectl apply -f deploy/install.yaml || true
kubectl wait --for=condition=Established crd/systemmonitors.kubeguard.io crd/systemerrors.kubeguard.io crd/incidents.kubeguard.io crd/remediationruns.kubeguard.io --timeout=60s
kubectl apply -f deploy/install.yaml
```
