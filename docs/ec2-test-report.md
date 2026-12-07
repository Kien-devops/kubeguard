# EC2 k3s Test Report (E2E)

Generated: 2026-12-07

## Execution Status: PASSED (Live AWS EC2 + k3s — Personal Edition)

- **Commit:** `e6d08a0`
- **Image:** `ghcr.io/kien-devops/kubeguard:sha-e6d08a0` (multi-arch `linux/amd64` + `linux/arm64` built via GitHub Actions run `47741561439`)
- **Region:** `ap-southeast-2`
- **Instance:** `i-0d45b5ce0ff875df0` (`t3.small`, Ubuntu 24.04, 20 GB gp3) — **Terminated & cleaned up (`$0.00` ongoing cost)**
- **Security Group / KeyPair:** Temporary SG `sg-0c3e336debf0d8382` (restricted to client `/32` on ports `22` and `30080`) and temporary KeyPair `kubeguard-e2e-tmp-1796613895` — **Deleted after test**

## 1. Baseline Endpoints & Policies

- `GET /healthz`, `/readyz`, `/api/status`, `/api/hygiene`, `/api/incidents`, `/api/topology`, `/api/policies`, `/metrics`, `/`: all returned `HTTP 200`.
- `GET /api/policies` confirmed safe defaults (`remediation.enabled: false`, `requireApproval: true`, all notification channels `false` until configured).

## 2. RBAC, Hygiene, Health Score & Expanded RCA

- `kubectl auth can-i get secrets --as=system:serviceaccount:kubeguard-system:kubeguard` → `no` (Zero `secrets` access preserved).
- Injected test faults in namespace `kubeguard-test`:
  - `orphan-test-pvc` (unmounted PVC)
  - `oom-test-pod` (16Mi limit allocating 64Mi → `OOMKilled` / exit 137)
  - `broken-api` (`CrashLoopBackOff` / exit 1)
  - `latest-nolimits-pod` (`busybox:latest` without resource limits)
- **Hygiene & Health Score (`/api/hygiene`):** Reported `healthScore: 72`, `6` hygiene findings (including `Orphaned` PVC `orphan-test-pvc` and `BestPractice` missing `resources.limits` / `:latest`).
- **Deterministic RCA (`/api/incidents?namespace=kubeguard-test`):** Grouped `oom-test-pod` with `pod-oom-killed` (`confidence: 96`).

## 3. Opt-In Real Remediation Verification

- Applied `deploy/rbac-remediation.yaml` and set `KUBEGUARD_REMEDIATION_ENABLED=true` on `deployment/kubeguard`.
- `POST /api/remediations` (`DeleteFailedPod` on `kubeguard-test/broken-api`) → `201 Created` (`rem-9eed5e5a88`, `phase: PendingApproval`).
- `POST /api/remediations/rem-9eed5e5a88/approve` (`approve: true`, `approvedBy: "e2e-runner"`) → `200 OK` (`phase: Succeeded`, `message: "Deleted failed pod kubeguard-test/broken-api"`).
