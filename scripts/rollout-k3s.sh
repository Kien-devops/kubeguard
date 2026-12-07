#!/usr/bin/env bash
set -euo pipefail

# KubeGuard Immutable Rollout Script for k3s-onprem
# Usage:
#   ./scripts/rollout-k3s.sh <image-tag>
# Example:
#   ./scripts/rollout-k3s.sh sha-a1b2c3d
#   ./scripts/rollout-k3s.sh latest

TAG="${1:-}"
NAMESPACE="${KUBEGUARD_NAMESPACE:-kubeguard-system}"
DEPLOYMENT="${KUBEGUARD_DEPLOYMENT:-kubeguard}"
CONTAINER="${KUBEGUARD_CONTAINER:-kubeguard}"
IMAGE_REPO="${KUBEGUARD_IMAGE_REPO:-ghcr.io/kien-devops/kubeguard}"
TIMEOUT="${ROLLOUT_TIMEOUT:-180s}"

log() {
  printf '[%s] %s\n' "$(date -u +'%Y-%m-%dT%H:%M:%SZ')" "$*"
}

die() {
  printf '[%s] ERROR: %s\n' "$(date -u +'%Y-%m-%dT%H:%M:%SZ')" "$*" >&2
  exit 1
}

if [[ -z "$TAG" ]]; then
  die "Missing image tag. Usage: $0 <sha-xxxxxxx | vX.Y.Z | latest>"
fi

if ! command -v kubectl >/dev/null 2>&1; then
  die "kubectl not found in PATH. Run this script on server-tang3 or a host with kubeconfig configured."
fi

IMAGE="${IMAGE_REPO}:${TAG}"

log "Checking cluster connectivity and target deployment ${NAMESPACE}/${DEPLOYMENT}..."
kubectl -n "$NAMESPACE" get deployment "$DEPLOYMENT" >/dev/null

PREVIOUS_IMAGE="$(kubectl -n "$NAMESPACE" get deployment "$DEPLOYMENT" -o jsonpath="{.spec.template.spec.containers[?(@.name=='${CONTAINER}')].image}")"
log "Current image: ${PREVIOUS_IMAGE}"
log "Target image : ${IMAGE}"

if [[ "$TAG" == "latest" ]]; then
  log "WARNING: ':latest' with imagePullPolicy=IfNotPresent may reuse a cached node image. Prefer immutable 'sha-<short>' tags."
  kubectl -n "$NAMESPACE" patch deployment "$DEPLOYMENT" \
    --type='json' \
    -p="[{\"op\":\"replace\",\"path\":\"/spec/template/spec/containers/0/imagePullPolicy\",\"value\":\"Always\"}]"
fi

log "Updating deployment image to ${IMAGE}..."
kubectl -n "$NAMESPACE" set image "deployment/${DEPLOYMENT}" "${CONTAINER}=${IMAGE}" --record=false

if [[ "$IMAGE" == "$PREVIOUS_IMAGE" ]]; then
  log "Image string unchanged; triggering rollout restart..."
  kubectl -n "$NAMESPACE" rollout restart "deployment/${DEPLOYMENT}"
fi

log "Waiting for rollout to complete (timeout=${TIMEOUT})..."
if ! kubectl -n "$NAMESPACE" rollout status "deployment/${DEPLOYMENT}" --timeout="$TIMEOUT"; then
  log "Rollout failed! Recent pod events:"
  kubectl -n "$NAMESPACE" get pods -l app.kubernetes.io/name=kubeguard -o wide
  kubectl -n "$NAMESPACE" describe pods -l app.kubernetes.io/name=kubeguard | tail -n 30
  die "Rollout did not become ready. To rollback: kubectl -n ${NAMESPACE} rollout undo deployment/${DEPLOYMENT}"
fi

RUNNING_POD="$(kubectl -n "$NAMESPACE" get pods -l app.kubernetes.io/name=kubeguard --field-selector=status.phase=Running -o jsonpath='{.items[0].metadata.name}')"
RUNNING_IMAGE_ID="$(kubectl -n "$NAMESPACE" get pod "$RUNNING_POD" -o jsonpath='{.status.containerStatuses[0].imageID}')"

log "Rollout succeeded!"
log "Running pod  : ${RUNNING_POD}"
log "Image digest : ${RUNNING_IMAGE_ID}"
log "Verify UI    : kubectl -n ${NAMESPACE} port-forward svc/kubeguard 8080:80"
