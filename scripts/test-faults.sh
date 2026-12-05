#!/usr/bin/env bash
set -euo pipefail

NAMESPACE="kubeguard-test"
KUBEGUARD_URL="${KUBEGUARD_URL:-http://localhost:8080}"

if [[ "${1:-}" == "--cleanup" ]]; then
  echo "Cleaning up namespace ${NAMESPACE}..."
  kubectl delete namespace "${NAMESPACE}" --ignore-not-found
  exit 0
fi

echo "1. Creating namespace ${NAMESPACE} and fault scenarios..."
kubectl apply -f - <<'EOF'
apiVersion: v1
kind: Namespace
metadata:
  name: kubeguard-test
---
# Fault 1: CrashLoopBackOff Pod with panic/ECONNREFUSED logs
apiVersion: v1
kind: Pod
metadata:
  name: broken-api
  namespace: kubeguard-test
  labels:
    app: broken-api
spec:
  restartPolicy: Always
  containers:
    - name: app
      image: busybox:1.36
      command:
        - sh
        - -c
        - |
          echo "$(date -u +%Y-%m-%dT%H:%M:%SZ) INFO starting broken-api"
          echo "$(date -u +%Y-%m-%dT%H:%M:%SZ) ERROR ECONNREFUSED 10.96.0.99:5432"
          echo "$(date -u +%Y-%m-%dT%H:%M:%SZ) panic: failed to connect to primary database"
          exit 1
---
# Fault 2: Multi-container Pod with failing initContainer and sidecar
apiVersion: v1
kind: Pod
metadata:
  name: multi-container-fault
  namespace: kubeguard-test
spec:
  initContainers:
    - name: init-schema
      image: busybox:1.36
      command: ["sh", "-c", "echo 'Fatal: schema migration failed'; exit 1"]
  containers:
    - name: app
      image: busybox:1.36
      command: ["sh", "-c", "sleep 3600"]
    - name: sidecar
      image: busybox:1.36
      command: ["sh", "-c", "echo 'ECONNREFUSED sidecar'; exit 1"]
---
# Fault 3: ImagePullBackOff
apiVersion: v1
kind: Pod
metadata:
  name: bad-image-pod
  namespace: kubeguard-test
spec:
  containers:
    - name: app
      image: ghcr.io/nonexistent/invalid-image:does-not-exist
---
# Fault 4: Service with 0 Ready Endpoints (selector mismatch)
apiVersion: v1
kind: Service
metadata:
  name: orphan-service
  namespace: kubeguard-test
spec:
  selector:
    app: non-existent-backend
  ports:
    - port: 80
      targetPort: 8080
---
# Fault 5: PVC stuck in Pending (non-existent StorageClass)
apiVersion: v1
kind: PersistentVolumeClaim
metadata:
  name: stuck-pvc
  namespace: kubeguard-test
spec:
  accessModes:
    - ReadWriteOnce
  storageClassName: non-existent-sc
  resources:
    requests:
      storage: 1Gi
---
# Fault 6: Failed Job
apiVersion: batch/v1
kind: Job
metadata:
  name: failing-job
  namespace: kubeguard-test
spec:
  backoffLimit: 1
  template:
    spec:
      restartPolicy: Never
      containers:
        - name: worker
          image: busybox:1.36
          command: ["sh", "-c", "echo 'Exception: batch job failed'; exit 1"]
EOF

echo "2. Waiting 25s for Pod restarts & KubeGuard reconciliation..."
sleep 25

echo "3. Checking SystemError & Incident CRs in ${NAMESPACE}:"
kubectl get systemerrors -n "${NAMESPACE}" || true
kubectl get incidents -n "${NAMESPACE}" || true

echo ""
echo "4. Fetching JSON errors from ${KUBEGUARD_URL}/api/errors?namespace=${NAMESPACE}:"
curl -sS "${KUBEGUARD_URL}/api/errors?namespace=${NAMESPACE}" | head -c 1200 || true
echo ""
echo ""
echo "5. Fetching Incidents from ${KUBEGUARD_URL}/api/incidents?namespace=${NAMESPACE}:"
curl -sS "${KUBEGUARD_URL}/api/incidents?namespace=${NAMESPACE}" | head -c 1200 || true
echo ""
echo ""
echo "6. Export Markdown report sample:"
curl -sS "${KUBEGUARD_URL}/api/errors/export?format=md&namespace=${NAMESPACE}" | head -n 40 || true
echo ""
echo "Run '$0 --cleanup' when finished."
