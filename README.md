# KubeGuard

[![CI/CD](https://github.com/Kien-devops/kubeguard/actions/workflows/ci-cd.yml/badge.svg)](https://github.com/Kien-devops/kubeguard/actions/workflows/ci-cd.yml)
[![Container Image](https://img.shields.io/badge/ghcr.io-kubeguard%3Alatest-0ea5e9?logo=docker&logoColor=white)](https://github.com/Kien-devops/kubeguard/pkgs/container/kubeguard)
[![Rust](https://img.shields.io/badge/rust-1.80%2B-orange?logo=rust)](Cargo.toml)
[![License](https://img.shields.io/badge/license-Apache--2.0-green)](Cargo.toml)

**KubeGuard** is a lightweight Kubernetes health monitoring, cluster hygiene, incident correlation, and deterministic root-cause analysis (RCA) platform. Written in Rust (`kube-rs` + `axum` + `rust-embed`) and packaged as a single ~64 MiB-footprint distroless binary with an embedded React/TypeScript Operations Console.

---

## Why KubeGuard?

- **Single Binary, Zero Stack Bloat:** No Prometheus, Alertmanager, Loki, or external database required—ideal for homelabs, k3s edge nodes, and production clusters alike.
- **Deterministic RCA First, AI On-Demand:** 14 deterministic causal rules correlate failures across workloads, pods, nodes, storage, and networking with zero LLM cost. Optional BYOK/Ollama AI Explain runs only when explicitly clicked.
- **Strict Least-Privilege by Default:** Ships with read-only workload RBAC, **zero `secrets` access**, non-root distroless runtime (`65532`), and opt-in remediation that is disabled by default.

---

## Architecture

```mermaid
flowchart LR
  K8s["Kubernetes API Server<br/>(Nodes, Pods, Workloads, Network, PVCs, ConfigMaps, Events)"] --> Collectors["Modular Collectors &amp; Hygiene<br/>(Timeout + Retry + Bounded Concurrency)"]
  Collectors --> Lifecycle["FindingTracker<br/>(CRD Hydration, Fingerprint, Dedup, TTL)"]
  Lifecycle --> RCA["Deterministic RCA Engine<br/>(14 Causal Rules, Topology, Timeline, Health Score)"]
  RCA --> Lease["Lease Leader Election<br/>(kubeguard-leader)"]
  Lease -->|Leader| CRDs["Reconcile CRDs<br/>SystemError + Incident + SystemMonitor.status"]
  Lease -->|Leader| Notify["Notification Dispatcher<br/>(Telegram, Discord, Slack, Webhook)"]
  RCA --> State["Shared Arc Snapshot + Pre-Serialized JSON + /metrics"]
  State --> HTTP["Axum HTTP + SSE + Gzip + Optional Bearer Auth"]
  HTTP --> UI["Embedded React Operations Console"]
  HTTP --> AI["On-Demand AI Explain (Gemini / OpenAI / Ollama)"]
  HTTP --> MCP["Built-in Read-Only MCP Server (kubeguard mcp)"]
```

Further documentation: [docs/architecture.md](docs/architecture.md) · [docs/rca-engine.md](docs/rca-engine.md) · [docs/api.md](docs/api.md) · [docs/ec2-test-cluster.md](docs/ec2-test-cluster.md) · [docs/ec2-test-report.md](docs/ec2-test-report.md)

---

## Key Capabilities

### 1. Deterministic RCA & Interactive Topology
- **14 Causal Rules:** Correlates `Deployment`/`StatefulSet`/`DaemonSet`/`Job` → `ReplicaSet` → `Pod` → `Node` / `PVC` / `ConfigMap` / `Secret` (metadata-only) and `Service` / `Ingress` routes—including `OOMKilled` (exit 137), CoreDNS failures, and ephemeral storage pressure.
- **Interactive SVG Topology:** Layered dependency graph (`Ingress → Service → Workload → ReplicaSet → Pod → Node/PVC`) with click-to-highlight blast radius and `Graph | List` toggle.

### 2. Cluster Hygiene & Health Score
- **Orphaned Resource Scanner:** Flags unmounted PVCs, zero-pod Services, unreferenced ConfigMaps, and stale completed Jobs (`> 24h`).
- **Best-Practice & Security Checks:** Detects missing `resources.limits`, `:latest` or untagged images, missing `readinessProbe`/`livenessProbe`, and `privileged: true` containers.
- **Health Score (`0–100`):** Continuously computed from active incidents, node readiness, and hygiene findings, exposed at `/api/hygiene` and on the Overview dashboard.

### 3. Live Troubleshooting & Operations Console
- **13 Dedicated Views:** Overview, Incidents (with RCA, Timeline, Blast Radius, and AI Explain), Findings, Hygiene, Workloads, Nodes, Network, Storage, Logs, Topology, Changes, Policies, and Settings.
- **Live SSE Pod Log Streaming:** Real-time `follow=true` log tailing (`/api/pods/:ns/:name/logs/stream`) with pause/resume, regex highlighting (`ERROR|WARN|panic|Fatal`), `--previous` crash logs, ANSI stripping, and 1-click `kubectl` command copy.
- **Command Palette (`Cmd+K` / `Ctrl+K`):** Instant keyboard navigation across pages, incidents, pods, and nodes.

### 4. Enriched Notifications (Zero-Spam)
- **Supported Channels:** Telegram Bot, Discord Webhook, Slack Webhook, and Generic JSON Webhook.
- **Smart Deduplication:** Fires only on new incidents, severity escalations (`Warning` → `Critical`), periodic reminders past `cooldownSeconds`, and recovery (`Resolved`), bundling top root cause, up to 5 log lines, and a `kubectl` check command.

### 5. Opt-In Remediation, AI Explain & MCP Server
- **Safe Remediation:** Disabled by default (`403 Forbidden`). When explicitly enabled via `KUBEGUARD_REMEDIATION_ENABLED=true` and `deploy/rbac-remediation.yaml`, supports approved `RestartRollout`, `DeleteFailedPod` (refuses healthy pods), and `ScaleWorkload` with `RemediationRun` CRD audit trail.
- **On-Demand AI Explain:** Bring your own key (`gemini`, `openai`) or local `ollama`. Automatically redacts IPv4s, Bearer/JWT tokens, and `password=/token=/secret=` values before sending context.
- **Built-in Read-Only MCP Server:** Run `kubeguard mcp` over stdio to query cluster health, incidents, RCA, hygiene, and pod logs directly from IDE/AI assistants.

---

## Quick Start & Deployment

### Option A: Read-Only Cluster Install (Recommended Default)

```bash
kubectl apply -f https://raw.githubusercontent.com/Kien-devops/kubeguard/main/deploy/install.yaml || true
kubectl wait --for=condition=Established \
  crd/systemmonitors.kubeguard.io \
  crd/systemerrors.kubeguard.io \
  crd/incidents.kubeguard.io \
  crd/remediationruns.kubeguard.io \
  --timeout=60s
kubectl apply -f https://raw.githubusercontent.com/Kien-devops/kubeguard/main/deploy/install.yaml

# Open Operations Console locally
kubectl -n kubeguard-system port-forward svc/kubeguard 8080:80
```

### Option B: Personal Edition (Kustomize Overlay with Opt-In Remediation)

```bash
git clone https://github.com/Kien-devops/kubeguard.git && cd kubeguard
# Optional: edit deploy/overlays/personal/kustomization.yaml to set API token or Telegram/Discord webhooks
kubectl apply -k deploy/overlays/personal
```

### Option C: Pull Multi-Arch Container Image (`linux/amd64`, `linux/arm64`)

```bash
docker pull ghcr.io/kien-devops/kubeguard:latest
```

### Option D: Local Development

```bash
# Build embedded frontend
cd web && npm ci && npm run build && cd ..

# Run against active kubeconfig
cargo run --bin kubeguard

# Regenerate CRD YAMLs in deploy/crds/
cargo run --bin crdgen
```

---

## Configuration (Environment Variables)

| Variable | Default | Description |
| :--- | :--- | :--- |
| `KUBEGUARD_ADDR` | `0.0.0.0:8080` | HTTP server bind address |
| `KUBEGUARD_NAMESPACE` | `kubeguard-system` | Default namespace for leader lease and CR reconciliation |
| `KUBEGUARD_API_TOKEN` | *(unset)* | Optional Bearer token protecting `/api/*` and `/metrics` (`/healthz` and `/readyz` stay public) |
| `KUBEGUARD_REMEDIATION_ENABLED` | `false` | Enables approved cluster-mutating remediations (requires `deploy/rbac-remediation.yaml`) |
| `KUBEGUARD_TELEGRAM_BOT_TOKEN` | *(unset)* | Telegram Bot token for incident alerts |
| `KUBEGUARD_TELEGRAM_CHAT_ID` | *(unset)* | Target Telegram chat/channel ID |
| `KUBEGUARD_DISCORD_WEBHOOK_URL` | *(unset)* | Discord webhook URL for incident alerts |
| `KUBEGUARD_SLACK_WEBHOOK_URL` | *(unset)* | Slack incoming webhook URL |
| `KUBEGUARD_WEBHOOK_URL` | *(unset)* | Generic JSON webhook URL |
| `KUBEGUARD_NOTIFY_COOLDOWN_SECS` | `900` | Minimum seconds between reminder alerts for the same incident (`30–86400`) |
| `KUBEGUARD_AI_PROVIDER` | *(unset)* | On-demand AI Explain provider: `gemini`, `openai`, or `ollama` |
| `KUBEGUARD_AI_API_KEY` | *(unset)* | API key for `gemini` or `openai` |
| `KUBEGUARD_AI_MODEL` | provider default | Override model (`gemini-2.5-flash`, `gpt-4o-mini`, `llama3.1`) |
| `KUBEGUARD_AI_BASE_URL` | provider default | Custom base URL (e.g. `http://localhost:11434` for Ollama) |
| `KUBEGUARD_URL` | `http://127.0.0.1:8080` | Base URL used by `kubeguard mcp` |

---

## Custom Resource Definitions (`kubeguard.io/v1alpha1`)

| CRD | Shortname | Purpose |
| :--- | :--- | :--- |
| `SystemMonitor` | `sm` | Configures watched namespaces (`["*"]`), `scanIntervalSeconds` (`5–3600`), and `logConfig` (`fetchPreviousLogs`, `tailLines`, `concurrency`, `patterns`). |
| `SystemError` | `se` | Individual cluster finding with deterministic DNS-1123 name, stable `fingerprint`, `firstSeen`, `lastSeen`, `occurrences`, `resolvedAt`, `evidenceRefs`, and `relatedResources`. |
| `Incident` | `inc` | Groups correlated findings by causal ownership with ranked `rootCauseCandidates`, `confidence`, `findingRefs`, timeline window, and `recommendedActions`. |
| `RemediationRun` | `rem` | Policy-gated remediation audit record (`RestartRollout`, `DeleteFailedPod`, `ScaleWorkload`, `RerunCollection`, `RefreshLogs`). |

---

## Built-In MCP Server (`kubeguard mcp`)

Expose live cluster diagnostics to any MCP-compatible IDE or AI assistant over stdio JSON-RPC 2.0:

```json
{
  "mcpServers": {
    "kubeguard": {
      "command": "kubeguard",
      "args": ["mcp"],
      "env": {
        "KUBEGUARD_URL": "http://127.0.0.1:8080"
      }
    }
  }
}
```

**Available Read-Only Tools:** `get_cluster_status`, `list_incidents`, `get_incident_rca`, `get_hygiene_report`, `get_pod_logs`.

---

## HTTP API & Observability

| Endpoint | Method | Description |
| :--- | :--- | :--- |
| `/healthz`, `/readyz` | `GET` | Liveness and Kubernetes readiness probes |
| `/metrics` | `GET` | Prometheus metrics (`kubeguard_is_leader`, `kubeguard_scans_total`, `kubeguard_active_findings`, `kubeguard_active_incidents`, etc.) |
| `/api/status`, `/api/policies` | `GET` | Cluster summary, collection health, remediation & notification policy status |
| `/api/incidents`, `/api/incidents/:id` | `GET` | Paginated incidents and full RCA detail |
| `/api/incidents/:id/explain` | `POST` | On-demand redacted AI explanation |
| `/api/errors`, `/api/errors/export` | `GET` | Filterable findings and Markdown/JSON export |
| `/api/hygiene` | `GET` | Cluster health score (`0–100`) and orphaned/best-practice findings |
| `/api/topology`, `/api/timeline` | `GET` | Dependency graph and cluster change timeline |
| `/api/events/stream` | `GET` | Real-time SSE snapshot stream |
| `/api/pods/:ns/:name/logs` | `GET` | Bounded pod logs (supports `?previous=true&tail=200`) |
| `/api/pods/:ns/:name/logs/stream` | `GET` | Live SSE pod log tailing (`follow=true`) |
| `/api/remediations`, `/api/remediations/:id/approve` | `GET`, `POST` | Request and approve/reject policy-gated remediations |

---

## Security Posture

- **Zero `secrets` RBAC:** `ClusterRole` (`kubeguard-readonly-operator`) never grants `get`, `list`, or `watch` on `secrets`.
- **Hardened Runtime:** `gcr.io/distroless/cc-debian12:nonroot`, `runAsUser: 65532`, `readOnlyRootFilesystem: true`, `allowPrivilegeEscalation: false`, `capabilities.drop: ["ALL"]`, `seccompProfile: RuntimeDefault`.
- **HTTP Hardening:** `x-content-type-options: nosniff`, `x-frame-options: DENY`, `referrer-policy: same-origin`, selector input validation, and bounded ANSI-stripped log responses.
