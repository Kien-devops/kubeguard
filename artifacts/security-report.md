# KubeGuard Security Report

Generated: 2026-12-06

## 1. RBAC & Least Privilege (`deploy/rbac.yaml`)
- **Zero `secrets` access**: The `ClusterRole` (`kubeguard-readonly-operator`) does NOT grant `get`, `list`, or `watch` on `secrets`.
- Pod Secret references in the topology graph (`src/collectors/pods.rs`, `src/rca/graph.rs`) only extract Secret *metadata names* from `Pod.spec`; Secret values are never read.
- `RemediationRun` execution is **disabled by default** (`enabled: false`, `approvalRequired: true`) and enforces explicit approval policy (`403 Forbidden` when disabled).

## 2. Container Runtime Hardening (`Dockerfile`, `deploy/deployment.yaml`)
- Multi-stage distroless image (`gcr.io/distroless/cc-debian12:nonroot`).
- `runAsNonRoot: true`, `runAsUser: 65532`, `runAsGroup: 65532`.
- `readOnlyRootFilesystem: true`.
- `allowPrivilegeEscalation: false`, `capabilities.drop: ["ALL"]`, `seccompProfile.type: RuntimeDefault`.

## 3. Input Validation & Bounds (`src/validation.rs`, `src/api/`)
- Field selector parameters (`kind`, `name`, `namespace`, `container`) are validated with `is_valid_selector_value` to prevent selector injection.
- `SystemMonitorSpec` validates/clamps `scanIntervalSeconds` (`5..=3600`), `tailLines` (`1..=2000`), `concurrency` (`1..=32`), namespace selectors, and regex patterns.
- Log responses are bounded (`MAX_LOG_SNIPPET_BYTES = 16 KiB`, `MAX_API_LOG_BYTES = 256 KiB`) and ANSI-stripped.
- `/api/errors/export` rejects unsupported formats with HTTP `400 Bad Request`.

## 4. Live Runtime & RBAC Verification (EC2 k3s)

- `kubectl auth can-i get secrets --as=system:serviceaccount:kubeguard-system:kubeguard` -> `no`
- `kubectl auth can-i list secrets --as=system:serviceaccount:kubeguard-system:kubeguard` -> `no`
- `kubectl auth can-i list endpointslices.discovery.k8s.io --as=system:serviceaccount:kubeguard-system:kubeguard` -> `yes`
- Runtime Pod (`kubeguard-6954dfb767-wwhgt`, image `ghcr.io/kien-devops/kubeguard:sha-743d488`):
  - `runAsNonRoot: true`, `runAsUser: 65532`, `runAsGroup: 65532`, `seccompProfile.type: RuntimeDefault`
  - `allowPrivilegeEscalation: false`, `readOnlyRootFilesystem: true`, `capabilities.drop: ["ALL"]`
- HTTP Security Headers verified live: `x-content-type-options: nosniff`, `x-frame-options: DENY`, `referrer-policy: same-origin`.
- `/api/policies`: `remediation.enabled: false`, `requireApproval: true`.

## 5. Image Vulnerability Scan
- Docker/Trivy/Docker Scout not available in this environment (`docker not found`).
