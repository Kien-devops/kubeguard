# KubeGuard Architecture

## Overview

KubeGuard is a Kubernetes health monitoring, incident correlation, and deterministic root-cause analysis (RCA) platform written in Rust (`kube-rs` + `axum` + `rust-embed`) with an embedded React + TypeScript operations console.

## Backend Modules

- `src/main.rs`: Entrypoint, tracing setup, Kubernetes client initialization with exponential backoff reconnect, and HTTP server startup.
- `src/k8s.rs`: `init_client()`, `retry_k8s()` with per-attempt timeout and exponential backoff for transient API errors, `is_transient_kube_error()`.
- `src/validation.rs`: Input validation & normalization (`scanIntervalSeconds`, `tailLines`, `concurrency`, namespace selectors, regex compilation, UTF-8 safe log truncation).
- `src/crd.rs`: Custom Resource Definitions under `kubeguard.io/v1alpha1`:
  - `SystemMonitor` (`sm`)
  - `SystemError` (`se`)
  - `Incident` (`inc`)
  - `RemediationRun` (`rem`)
- `src/collectors/`:
  - `mod.rs`: Concurrent resource listing with partial-failure tracking (`failed_kinds` & `collection_health`).
  - `nodes.rs`: Node readiness, pressure conditions, optional `metrics.k8s.io/v1beta1` NodeMetrics.
  - `pods.rs`: Multi-container & initContainer inspection, Pending 45s grace period, Evicted/Failed/Probe Unhealthy detection, metadata-only PVC/ConfigMap/Secret reference extraction.
  - `workloads.rs`: Deployments, ReplicaSets (ownership indexing), StatefulSets, DaemonSets, Jobs.
  - `network.rs`: Services, Endpoints, and Ingress backend validation.
  - `storage.rs`: PVC binding health.
  - `logs.rs`: Bounded-concurrency log scanning across all containers and initContainers, `--previous` crash logs, ANSI stripping, and byte caps.
  - `events.rs`: Kubernetes Event indexing.
- `src/lifecycle.rs`: `FindingTracker` for fingerprint-based deduplication and lifecycle tracking (`firstSeen`, `lastSeen`, `occurrences`, `resolvedAt`, `status`).
- `src/rca/`:
  - `mod.rs`: Incident grouping and RCA orchestration.
  - `graph.rs`: Dependency topology builder.
  - `rules.rs`: Deterministic causal rules.
  - `timeline.rs`: Chronological evidence timeline builder.
- `src/metrics.rs`: Prometheus exposition metrics registry (`/metrics`).
- `src/sync.rs`: Lease leader election (`kubeguard-leader`), resource watchers, debounced reconciliation, SSA CR sync with partial-failure protection.
- `src/api/`: Modular Axum HTTP handlers (`health.rs`, `status.rs`, `errors.rs`, `events.rs`, `logs.rs`, `resources.rs`, `mod.rs`).

## Frontend Architecture (`web/src/`)

- `schemas/api.ts` & `types/index.ts`: Zod runtime schemas and inferred TypeScript types (no `any`).
- `api/client.ts`: Typed fetch client validating all responses via Zod.
- `hooks/`: `useClusterStream.ts` (TanStack Query + SSE `/api/events/stream`), `useTheme.ts`, `useUrlFilters.ts`.
- `components/`: `AppShell.tsx`, `ErrorBoundary.tsx`, `ToastProvider.tsx`, `StatusBadge.tsx`, `Skeleton.tsx`, `VirtualTable.tsx`.
- `features/`: `incidents/`, `findings/`, `resources/`, `topology/`, `timeline/`, `logs/`, `settings/`.
