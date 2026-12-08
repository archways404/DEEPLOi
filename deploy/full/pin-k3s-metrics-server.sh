#!/bin/sh
# K3s owns the packaged Metrics Server RBAC and APIService. Re-pin its
# Deployment after the packaged add-ons reconcile on startup.
set -eu

k3s_bin=${1:-k3s}
kubeconfig=${2:-/etc/rancher/k3s/k3s.yaml}
kubectl_bin=${3:-kubectl}
version=$("$k3s_bin" --version | awk 'NR == 1 {print $3}')
case "$version" in
  v1.37.2+k3s1)
    tag=v0.9.0
    digest=sha256:d9862115e7c7881280d3d75ca26bda8ffc0fc213315979575bf23ce9826205c0
    ;;
  v1.37.3+k3s1)
    tag=v0.9.1
    digest=sha256:9b0ba1926e1d3089673f45461c3c1416109dea33b3ba3434048defd380df329b
    ;;
  *)
    printf 'No DEEPLOi Metrics Server digest is pinned for %s.\n' "$version" >&2
    exit 1
    ;;
esac
image="docker.io/rancher/mirrored-metrics-server:$tag@$digest"

query() {
  "$kubectl_bin" --kubeconfig "${kubeconfig:-/etc/rancher/k3s/k3s.yaml}" --request-timeout=5s -n kube-system "$@"
}

attempt=0
while [ "$attempt" -lt 60 ]; do
  current=$(query get deployment metrics-server -o 'jsonpath={.spec.template.spec.containers[?(@.name=="metrics-server")].image}' 2>/dev/null || true)
  case "$current" in
    "$image") exit 0 ;;
    "rancher/mirrored-metrics-server:$tag"|"docker.io/rancher/mirrored-metrics-server:$tag")
      if query set image deployment/metrics-server "metrics-server=$image" >/dev/null; then
        exit 0
      fi
      ;;
  esac
  attempt=$((attempt + 1))
  sleep 2
done
printf 'Could not pin the packaged Metrics Server deployment for %s.\n' "$version" >&2
exit 1
