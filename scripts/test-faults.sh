#!/usr/bin/env bash
set -euo pipefail

NAMESPACE="kubeguard-test"
KUBEGUARD_URL="${KUBEGUARD_URL:-http://localhost:8080}"

if [[ "${1:-}" == "--cleanup" ]]; then
  echo "Cleaning up namespace ${NAMESPACE}..."
  kubectl delete namespace "${NAMESPACE}" --ignore-not-found
  exit 0
fi

echo "1. Creating namespace ${NAMESPACE} and sample faults..."
kubectl apply -f - <<'EOF'
apiVersion: v1
kind: Namespace
metadata:
  name: kubeguard-test
---
# Fault 1: CrashLoopBackOff Pod with panic/ECONNREFUSED logs for --previous extraction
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
# Fault 2: Service with 0 Ready Endpoints (selector mismatch)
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
# Fault 3: PVC stuck in Pending (non-existent StorageClass)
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
EOF

echo "2. Waiting 20s for Pod restart & KubeGuard reconciliation..."
sleep 20

echo "3. Checking SystemError CRs in ${NAMESPACE}:"
kubectl get systemerrors -n "${NAMESPACE}" || true

echo ""
echo "4. Fetching JSON errors from ${KUBEGUARD_URL}/api/errors?namespace=${NAMESPACE}:"
curl -sS "${KUBEGUARD_URL}/api/errors?namespace=${NAMESPACE}" | head -c 1200 || true
echo ""
echo ""
echo "5. Export Markdown report sample:"
curl -sS "${KUBEGUARD_URL}/api/errors/export?format=md&namespace=${NAMESPACE}" | head -n 40 || true
echo ""
echo "Run '$0 --cleanup' when finished."
