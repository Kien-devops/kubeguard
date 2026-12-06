# EC2 k3s Test Report (E2E)

Generated: 2026-12-06

## Execution Status: PASSED (Live AWS EC2 + k3s)

- **Commit:** `743d488f84b529c2197a90363f9ec7e6d1ce6406`
- **Image:** `ghcr.io/kien-devops/kubeguard:sha-743d488` (`sha256:e84ead975f8fa3c44974c28ac657e4f13b85946213cab7ee0ea8de6d845fe3ac`)
- **AWS Account:** `<AWS_ACCOUNT_ID>` (`<IAM_USER_ARN>`)
- **Region / AZ:** `ap-southeast-2` / `ap-southeast-2b`
- **VPC / Subnet:** `<VPC_ID>` / `<SUBNET_ID>`
- **Instance:** `<EC2_INSTANCE_ID>` (`t3.small`, Ubuntu 24.04.5 LTS `ami-02929a2256f3ab695`, 20 GB gp3)
- **Security Group:** `<TEMP_SG_ID>` (ports `22` and `30080` restricted to `<CLIENT_IP>/32`)
- **Public Endpoint (during test):** `http://<EC2_PUBLIC_IP>:30080`

## 1. k3s Bootstrap & Deployment Verification

- Node `ip-172-31-39-110` (`v1.37.3+k3s1`, `containerd://2.3.7-k3s1`) reached `Ready` with Traefik disabled.
- All 4 CRDs established (`systemmonitors.kubeguard.io`, `systemerrors.kubeguard.io`, `incidents.kubeguard.io`, `remediationruns.kubeguard.io`).
- `deployment "kubeguard" successfully rolled out` (`kubeguard-6954dfb767-wwhgt` `1/1 Running`).
- `SystemMonitor/cluster-default` active (`namespaces: ["*"]`, `scanIntervalSeconds: 30`, `isLeader: true`).
- `collectionHealth` reported `EndpointSlice` (`ok: true`, `count: 4`) alongside all monitored Kubernetes kinds.

## 2. API, Security Headers, Caching & Remediation Verification

- `GET /healthz`, `/readyz`, `/api/status`, `/api/errors`, `/api/incidents`, `/api/topology`, `/api/timeline`, `/api/policies`, `/api/resources`, `/api/remediations`, `/metrics`, `/`: all `HTTP 200`.
- Response security headers verified on API routes: `x-content-type-options: nosniff`, `x-frame-options: DENY`, `referrer-policy: same-origin`.
- Cache headers verified: `GET /` returned `cache-control: no-cache`; `/assets/index-CfBmuoXZ.js` (425,382 B) and `/assets/index-ksTZb839.css` (19,373 B) returned `cache-control: public, max-age=31536000, immutable`.
- `/metrics`: `kubeguard_is_leader 1`, `kubeguard_k8s_api_errors_total 0`, `kubeguard_reconciliation_errors_total 0`; `kubeguard_scans_total` progressed normally (`7` -> `9` over ~60s baseline, no status-patch rescan storm).
- `GET /api/events/stream` (SSE): streamed `event: snapshot` payloads cleanly.
- Remediation validation & state transitions verified:
  - `POST /api/remediations` blank `reason` -> `400 Bad Request`
  - `POST /api/remediations` `ScaleWorkload` missing `replicas` -> `400 Bad Request`
  - `POST /api/remediations` valid `RestartRollout` -> `201 Created` (`rem-eb84849e62`, `phase: Disabled`, `approvalStatus: Pending`)
  - `POST /api/remediations/rem-eb84849e62/approve` (`approve: true`) -> `403 Forbidden`
  - `POST /api/remediations/rem-eb84849e62/approve` (`approve: false`, `approvedBy: "e2e-tester"`) -> `200 OK` (`phase: Rejected`, `message: "Rejected by e2e-tester"`)
  - Repeat `approve: false` on finalized `rem-eb84849e62` -> `409 Conflict`

## 3. Fault Injection & Deterministic RCA

Executed `scripts/test-faults.sh` manifests plus `Deployment/unavailable-deploy`, `Ingress/broken-default-ing` (`defaultBackend` referencing missing `nonexistent-svc`), and `Deployment/pvc-owner-deploy` mounting `PersistentVolumeClaim/owned-stuck-pvc`:

- **Detected 15 `SystemError` findings with 15/15 unique fingerprints** (no duplicates):
  - `bad-image-pod` (`ImagePullBackOff` / `ErrImagePull`, Critical)
  - `broken-api` (`CrashLoopBackOff` / exit code 1, Warning)
  - `multi-container-fault` (`init/init-schema` exit code 1, Warning)
  - `orphan-service` (`Service` 0 Ready Endpoints, Critical)
  - `stuck-pvc` (`PersistentVolumeClaim` Pending, Warning)
  - `failing-job` (`Job` failed + 2 failed worker pods, Critical/Warning)
  - `unavailable-deploy` (`Deployment` ready replicas `0/2` + 2 crashing pods, Critical/Warning)
  - `broken-default-ing` (`Ingress` backend invalid via `defaultBackend`, Warning)
  - `pvc-owner-deploy` + `owned-stuck-pvc` (`Deployment` 0/1 + `Pod` Pending + `PVC` Pending, Critical/Warning)
- **Grouped into 9 `Incident` CRs** with `rootCauseCandidates`, `evidence`, and `confidence` (`88`–`95`):
  - `inc-group-kubeguard-test-deployment-pvc-owner-deploy-d605f0` grouped 3 findings (`Deployment`, `Pod`, `owned-stuck-pvc`) with `pod-pending-pvc` (`confidence: 95`) and `workload-unavailable` (`confidence: 85`).
  - `inc-group-kubeguard-test-ingress-broken-default-ing-f46655` reported `ingress-broken-backend` (`confidence: 92`).
- `GET /api/topology`: 41 unique nodes, 37 edges, includes placeholder `Service:kubeguard-test/nonexistent-svc` (`statusLabel: "Missing"`).
- `GET /api/timeline`: 50 entries sorted descending; 0 log timeline details started with `[container]`.
- `GET /api/errors/export`: `?format=json&search=ImagePullBackOff` returned `1` matching finding (`bad-image-pod`); `?format=md&namespace=kubeguard-test` included `Occurrences`, `Fingerprint`, and `First Seen`.
- `/metrics` post-faults: `kubeguard_reconciliation_errors_total 0`, `kubeguard_k8s_api_errors_total 0`.

## 4. Cleanup Lifecycle, Graceful Shutdown & RBAC Verification

- After `kubectl delete namespace kubeguard-test`: `SystemError` and `Incident` CRs returned `No resources found`; `/api/status` reported `activeErrors: {critical: 0, warning: 0, total: 0}`, `activeIncidents: 0`.
- `kubectl -n kubeguard-system rollout restart deployment/kubeguard`:
  - Previous pod (`kubeguard-6954dfb767-wwhgt`) logged `Shutdown signal received; stopping watchers and releasing leader lease` and `Released KubeGuard leader lease on shutdown`.
  - Replacement pod (`kubeguard-5f49d7d666-2ccn6`) acquired lease (`kubeguard-5f49d7d666-2ccn6-1-219fc679`) and reported `kubeguard_is_leader 1`, `kubeguard_reconciliation_errors_total 0`.
- **RBAC & Runtime Hardening:**
  - `kubectl auth can-i get secrets --as=system:serviceaccount:kubeguard-system:kubeguard` -> `no`
  - `kubectl auth can-i list secrets --as=system:serviceaccount:kubeguard-system:kubeguard` -> `no`
  - `kubectl auth can-i list endpointslices.discovery.k8s.io --as=system:serviceaccount:kubeguard-system:kubeguard` -> `yes`
  - Pod `securityContext`: `runAsNonRoot: true`, `runAsUser: 65532`, `runAsGroup: 65532`, `seccompProfile.type: RuntimeDefault`
  - Container `securityContext`: `allowPrivilegeEscalation: false`, `readOnlyRootFilesystem: true`, `capabilities.drop: ["ALL"]`
  - *UI Limitation: no headless browser automation was run; interactive SPA views were verified via HTTP static asset delivery (`/` + hashed JS/CSS) and backend API endpoints.*
