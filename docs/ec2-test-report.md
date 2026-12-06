# EC2 k3s Test Report (E2E)

Generated: 2026-12-06

## Execution Status: PASSED (Live AWS EC2 + k3s)

- **Commit:** `b03806f96b34a11405cdeca13afcbabea87790df`
- **Image:** `ghcr.io/kien-devops/kubeguard:sha-b03806f` (`sha256:250fc9bb634afa841a430d6a3d6a421a1fdc920bf431337c15595c69785816ed`)
- **AWS Account:** `<AWS_ACCOUNT_ID>` (`<IAM_USER_ARN>`)
- **Region / AZ:** `ap-southeast-2` / `ap-southeast-2a`
- **VPC / Subnet:** `<VPC_ID>` / `<SUBNET_ID>`
- **Instance:** `<EC2_INSTANCE_ID>` (`t3.small`, Ubuntu 24.04.5 LTS `ami-02929a2256f3ab695`, 20 GB gp3)
- **Security Group:** `<TEMP_SG_ID>` (ports `22` and `30080` restricted to `<CLIENT_IP>/32`)
- **Public Endpoint (during test):** `http://<EC2_PUBLIC_IP>:30080`

## 1. k3s Bootstrap & Deployment Verification

- Node `ip-172-31-14-31` (`v1.37.3+k3s1`, `containerd://2.3.7-k3s1`) reached `Ready` with Traefik disabled.
- All 4 CRDs established (`systemmonitors.kubeguard.io`, `systemerrors.kubeguard.io`, `incidents.kubeguard.io`, `remediationruns.kubeguard.io`).
- `deployment "kubeguard" successfully rolled out` (`kubeguard-7cbc7dcc48-4j55j` `1/1 Running`).
- `SystemMonitor/cluster-default` active (`namespaces: ["*"]`, `isLeader: true`).

## 2. API & Metrics Verification

- `GET /healthz`: `HTTP 200` (`k8sConnected: true`)
- `GET /readyz`: `HTTP 200` (`status: "ready"`, `k8sConnected: true`)
- `GET /api/status`: `HTTP 200` (`nodes: 1 healthy`, `pods: 5 healthy`, `services: 4 healthy`, `staleSnapshot: false`)
- `GET /api/errors`, `GET /api/incidents`, `GET /api/topology`, `GET /api/timeline`, `GET /api/policies`, `GET /api/resources`, `GET /api/remediations`: all `HTTP 200`
- `GET /metrics`: `HTTP 200` (`kubeguard_k8s_api_errors_total 0`, `kubeguard_scans_total 49+`)
- `GET /api/events/stream` (SSE): streamed `event: snapshot` payloads cleanly.

## 3. Fault Injection & Deterministic RCA

Executed `scripts/test-faults.sh` plus `Deployment/unavailable-deploy` (replicas `2`, `timeout` log):

- **Detected 11 `SystemError` findings with 11/11 unique fingerprints** (no abnormal duplicates):
  - `bad-image-pod` (`ImagePullBackOff` / `ErrImagePull`, Critical)
  - `broken-api` (CrashLoopBackOff + `ECONNREFUSED` / `panic` logs, Warning)
  - `multi-container-fault` (`init/init-schema` + sidecar failure, Warning)
  - `orphan-service` (`Service` 0 Ready Endpoints, Critical)
  - `stuck-pvc` (`PersistentVolumeClaim` Pending, Warning)
  - `failing-job` (`Job` failed + 2 failed worker pods, Critical/Warning)
  - `unavailable-deploy` (`Deployment` ready replicas `0/2` / `1/2`, `timeout` log finding, Warning)
- **Grouped into 7 `Incident` CRs** with `rootCauseCandidates`, `evidence`, `confidence` (`88`–`95`), and `recommendedActions` (e.g. `inc-group-kubeguard-test-deployment-unavailable-deploy-e70a2f` with `ruleId: workload-unavailable`, `confidence: 93`).
- `GET /api/timeline`: returned 61 entries sorted descending by timestamp.
- **Cleanup lifecycle:** After `./scripts/test-faults.sh --cleanup`, `SystemError` and `Incident` CRs returned to `No resources found` and `/api/status` reported `activeErrors: {critical: 0, warning: 0, total: 0}`, `activeIncidents: 0`.

## 4. UI & Security Verification

- **UI:** `GET /` (`HTTP 200`, 490 B), `/assets/index-dP2tbdMK.js` (`HTTP 200`, 424,997 B), `/assets/index-ksTZb839.css` (`HTTP 200`, 19,373 B). *Limitation: no headless browser automation was run; interactive SPA views/dark-light/responsive layout were verified via HTTP static asset delivery and API endpoints.*
- **Security:**
  - `kubectl auth can-i get secrets --as=system:serviceaccount:kubeguard-system:kubeguard` -> `no`
  - `kubectl auth can-i list secrets --as=system:serviceaccount:kubeguard-system:kubeguard` -> `no`
  - Pod `securityContext`: `runAsNonRoot: true`, `runAsUser: 65532`, `runAsGroup: 65532`, `seccompProfile.type: RuntimeDefault`
  - Container `securityContext`: `allowPrivilegeEscalation: false`, `readOnlyRootFilesystem: true`, `capabilities.drop: ["ALL"]`
  - `/api/policies`: `remediation.enabled: false`, `requireApproval: true`
  - Image scan: Docker/Trivy not installed locally (`docker not found`).
