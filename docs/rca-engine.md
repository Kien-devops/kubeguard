# Deterministic Root Cause Analysis (RCA) Engine

KubeGuard's RCA engine (`src/rca/`) correlates raw findings (`SystemError`) into grouped `Incident` records without requiring external AI dependencies.

## 1. Dependency Topology (`src/rca/graph.rs`)

Builds a directed graph from each cluster snapshot:
- `Deployment` --`manages`--> `ReplicaSet` --`owns`--> `Pod`
- `StatefulSet` / `DaemonSet` / `Job` --`owns`--> `Pod`
- `Pod` --`scheduled-on`--> `Node`
- `Pod` --`mounts`--> `PersistentVolumeClaim`
- `Pod` --`references`--> `ConfigMap` / `Secret` (metadata names only; Secret values are never read)
- `Service` --`routes-to`--> `Pod` (via EndpointSlice with Endpoints fallback)
- `Ingress` --`routes-to`--> `Service`

## 2. Incident Grouping (`src/rca/mod.rs`)

Findings are grouped by causal ownership:
- Pods owned by a `ReplicaSet`/`Deployment`, `StatefulSet`, `DaemonSet`, or `Job` are grouped under their parent workload.
- Pending Pods owned by a workload group their unbound `PVC` into that parent workload; standalone Pending Pods/PVCs group under `PVC/<name>`.
- Standalone resources are grouped by `(namespace, kind/name)`.

## 3. Causal Rules (`src/rca/rules.rs`)

| Rule ID | Trigger Condition | Confidence |
| :--- | :--- | :--- |
| `pod-pending-pvc` | Pod is `Pending` and mounts an unbound `PVC` | 95 |
| `node-pressure-eviction` | Node has `NotReady` or pressure condition and Pod is `Evicted`/`NotReady` | 92 |
| `pod-oomkilled` | Container terminated with `OOMKilled` or exit code `137` | 96 |
| `pod-image-pull` | Container waiting with `ImagePullBackOff` or `ErrImagePull` | 95 |
| `pod-config-error` | Container waiting with `CreateContainerConfigError` | 95 |
| `pod-probe-unhealthy` | Container readiness/liveness probe failing or unready past grace period | 89 |
| `pod-failed` | Pod terminated in `Failed` state or `DeadlineExceeded` | 90 |
| `pod-log-error` | Application error pattern matched in container logs | 84 |
| `pod-crashloop-app-error` | `CrashLoopBackOff` or non-zero exit code with log/event evidence | 90 |
| `workload-unavailable` | Deployment/StatefulSet/DaemonSet ready replicas below desired | 80–85 |
| `service-no-endpoints` | Service has 0 ready endpoints | 88–92 |
| `ingress-broken-backend` | Ingress references missing Service or port | 92 |
| `pvc-provisioning-failed` | PVC in `Pending` or `Lost` phase | 91 |
| `job-failed` | Job has `Failed` condition or failed attempts | 90 |
| `node-not-ready` | Node condition reports `NotReady` | 95 |
| `node-pressure` | Node reports `MemoryPressure`, `DiskPressure`, `PIDPressure`, or `NetworkUnavailable` | 90 |

Each `Incident` outputs ranked `rootCauseCandidates`, `confidence`, `evidence`, `alternativeHypotheses`, `recommendedActions`, `suggestedChecks`, and a chronological `timeline`.
