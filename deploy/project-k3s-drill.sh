# The drill restores the original datastore into disposable volumes. An
# agentless server with only loopback connectivity cannot run saved workloads.
cleanup_drill() {
  local id
  id=$(docker ps -aq --filter "label=io.deplj.bundle=$project" --filter "label=io.deplj.drill=$operation") || return 1
  case "$id" in
    '') ;;
    *[!0-9a-f]*) return 1 ;;
    *) docker rm -f "$id" >/dev/null || return 1 ;;
  esac
  remove_project_volumes "$staging"
}

verify_drill_storage() {
  local id=$1 resources paths
  resources=$(docker exec "$id" kubectl --request-timeout=5s get pv -o json) || return 1
  paths=$(printf '%s' "$resources" | jq -r '
    .items[].spec | select(.storageClassName == "local-path") | (.hostPath.path // .local.path // "")
    | select(startswith("/var/lib/rancher/k3s/storage/"))') || return 1
  if [ -n "$paths" ]; then
    printf '%s\n' "$paths" | docker exec -i "$id" sh -ec '
      while IFS= read -r path; do
        directory=$(realpath "$path")
        case "$directory" in /var/lib/rancher/k3s/storage/*) ;; *) exit 1 ;; esac
        test -d "$directory"
        ls -A "$directory" >/dev/null
        sample=$(find "$directory" -type f -print -quit)
        if [ -n "$sample" ]; then head -c 1 "$sample" >/dev/null; fi
      done
    ' || return 1
  fi
  printf '%s' "$resources" | jq -ce '{
    volumes: [.items[].spec | select(.storageClassName == "local-path" and
      ((.hostPath.path // .local.path // "") | startswith("/var/lib/rancher/k3s/storage/")))] | length,
    external_volumes: [.items[].spec | select(.storageClassName != "local-path" or
      ((.hostPath.path // .local.path // "") | startswith("/var/lib/rancher/k3s/storage/") | not))] | length
  }'
}

run_drill() {
  local id storage attempt=0
  staging="$container_name-drill-$operation"
  cleanup_drill || return 1
  if ! restore_into_staging; then
    cleanup_drill || true
    return 1
  fi
  id=$(docker run -d --network none --cap-add NET_ADMIN \
    --security-opt no-new-privileges --entrypoint /bin/sh \
    --name "$staging" --hostname "$service" \
    --label "io.deplj.bundle=$project" --label "io.deplj.drill=$operation" \
    --mount "type=volume,source=$staging-data,target=/var/lib/rancher/k3s" \
    --mount "type=volume,source=$staging-node,target=/etc/rancher/node" \
    "$(active_project_image)" -ec '
      ip addr add 10.250.0.2/32 dev lo
      exec k3s server --disable-agent --node-ip=10.250.0.2 --advertise-address=10.250.0.2 \
        --disable=traefik,servicelb --egress-selector-mode=disabled
    ') || {
      cleanup_drill || true
      return 1
    }
  while [ "$attempt" -lt 60 ]; do
    if docker exec "$id" kubectl --request-timeout=3s get --raw=/readyz >/dev/null 2>&1; then
      storage=$(verify_drill_storage "$id") || {
        cleanup_drill || true
        return 1
      }
      cleanup_drill || return 1
      jq -n --arg id "$operation" --arg backup_id "$backup" \
        --arg verified_at "$(date -u '+%Y-%m-%dT%H:%M:%SZ')" --argjson storage "$storage" \
        '{id:$id,backup_id:$backup_id,verified_at:$verified_at} + $storage' > "$service.drill.verified.tmp" || return 1
      mv "$service.drill.verified.tmp" "$service.drill.verified"
      return
    fi
    if [ "$(docker inspect --format '{{.State.Running}}' "$id")" = false ]; then break; fi
    attempt=$((attempt + 1))
    sleep 2
  done
  docker logs --tail 8 "$id" >&2
  cleanup_drill || true
  return 1
}
