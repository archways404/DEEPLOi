# Sourced by runtime-controller.sh. Project names, operation IDs, and archive IDs
# are validated by the controller before they are used in names or paths.
BACKUP_ROOT=/var/lib/deplj-project-backups
BACKUP_KEY=/run/deplj-backup-key/identity

configure_backups() {
  rm -f project-backup-image
  if [ -n "${DEPLJ_PROJECT_BACKUP_AGE_KEY:-}" ]; then
    printf '%s\n' "$DEPLJ_PROJECT_BACKUP_AGE_KEY" > "$BACKUP_KEY"
    recipient=$(age-keygen -y "$BACKUP_KEY" 2>/dev/null) || recipient=
    if [ -n "$recipient" ]; then
      printf '%s\n' "$BUNDLED_K3S_IMAGE" > project-backup-image
    fi
  fi
  unset DEPLJ_PROJECT_BACKUP_AGE_KEY
}

set_backup_status() {
  jq -n --arg id "$operation" --arg kind "$action" --arg status "$1" --arg detail "${2:-}" \
    '{id:$id,kind:$kind,status:$status,detail:$detail}' > "$service.backup.state.tmp"
  mv "$service.backup.state.tmp" "$service.backup.state"
}

active_volume_prefix() {
  local generation
  generation=$(active_project_generation) || return 1
  if uuid_valid "$generation"; then
    printf '%s-restore-%s\n' "$container_name" "$generation"
  else
    printf '%s\n' "$container_name"
  fi
}

project_container() {
  docker ps -aq --filter "label=io.deplj.bundle=$project" --filter "label=io.deplj.project-k3s=$suffix"
}

project_volumes_present() {
  docker volume inspect "$1-data" "$1-node" >/dev/null 2>&1
}

quiesce_project() {
  local id
  id=$(project_container) || return 1
  case "$id" in
    '') return 0 ;;
    *[!0-9a-f]*) return 1 ;;
  esac
  docker stop "$id" >/dev/null && docker rm "$id" >/dev/null || return 1
  rm -f "$service.kubeconfig" "$service.kubeconfig.tmp"
}

start_project() {
  local network
  network=$(docker network ls -q --filter "label=com.docker.compose.project=$project" --filter "label=com.docker.compose.network=default") || return 1
  case "$network" in ''|*[!0-9a-f]*) return 1 ;; esac
  docker run -d --privileged --restart unless-stopped --stop-timeout 20 \
    --name "$container_name" --hostname "$service" --network "$network" --network-alias "$service" \
    --label "io.deplj.bundle=$project" --label "io.deplj.project-k3s=$suffix" \
    --mount "type=volume,source=$1-data,target=/var/lib/rancher/k3s" \
    --mount "type=volume,source=$1-node,target=/etc/rancher/node" \
    "${2:-$(active_project_image)}" server --disable=traefik,servicelb --tls-san="$service"
}

external_storage_count() {
  local id
  id=$(project_container) || return 1
  [ -n "$id" ] || return 1
  docker exec "$id" kubectl --request-timeout=5s get pv -o json 2>/dev/null |
    jq -er '[.items[].spec | select(
      .storageClassName != "local-path" or
      ((.hostPath.path // .local.path // "") | startswith("/var/lib/rancher/k3s/storage/") | not)
    )] | length'
}

archive_volumes() {
  docker run --rm --network none --read-only --entrypoint /bin/sh \
    --mount "type=volume,source=$1-data,target=/data,readonly" \
    --mount "type=volume,source=$1-node,target=/node,readonly" \
    "$(active_project_image)" -ec '
      test -s /data/server/token
      test -s /data/server/db/state.db
      set -- data/server node
      if [ -d /data/storage ]; then set -- "$@" data/storage; fi
      tar -czf - -C / "$@"
    '
}

save_backup() {
  local id prefix count kind archive bytes digest created
  id=$1 prefix=$2 count=$3 kind=$4
  archive="$library/$id.tar.gz.age"
  if [ -f "$library/$id.json" ]; then return 0; fi
  project_volumes_present "$prefix" || return 1
  archive_volumes "$prefix" | age -r "$recipient" > "$archive.tmp" || return 1
  bytes=$(stat -c '%s' "$archive.tmp") || return 1
  digest=$(sha256sum "$archive.tmp") || return 1
  created=$(date -u '+%Y-%m-%dT%H:%M:%SZ') || return 1
  jq -n --arg id "$id" --arg project_id "$suffix" --arg image "$(active_project_image)" \
    --arg created_at "$created" --arg kind "$kind" --arg sha256 "${digest%% *}" \
    --argjson size "$bytes" --argjson external_volumes "$count" \
    '{format:1,id:$id,project_id:$project_id,image:$image,created_at:$created_at,kind:$kind,
      sha256:$sha256,size:$size,external_volumes:$external_volumes}' > "$library/$id.json.tmp" || return 1
  mv "$archive.tmp" "$archive" || return 1
  mv "$library/$id.json.tmp" "$library/$id.json"
}

restore_into_staging() {
  local archive metadata digest expected restore_image
  restore_image=${1:-$(active_project_image)}
  archive="$library/$backup.tar.gz.age"
  metadata="$library/$backup.json"
  jq -e --arg id "$backup" --arg image "$restore_image" --arg group "$suffix" \
    '.format == 1 and .id == $id and .image == $image and .project_id == $group' "$metadata" >/dev/null || return 1
  expected=${2:-$(jq -er '.sha256' "$metadata")}
  digest=$(sha256sum "$archive") || return 1
  [ "${digest%% *}" = "$expected" ] || return 1
  # After an interrupted verification there may still be a staged container.
  case "$action" in restore|upgrade|rollback) discard_staged_container || return 1 ;; esac
  remove_project_volumes "$staging" || return 1
  age -d -i "$BACKUP_KEY" "$archive" | docker run --rm -i --network none --read-only \
    --entrypoint /bin/sh \
    --mount "type=volume,source=$staging-data,target=/data" \
    --mount "type=volume,source=$staging-node,target=/node" \
    "$restore_image" -ec 'tar -xzf - -C / && test -s /data/server/token && test -s /data/server/db/state.db'
}

verify_restored_api() {
  local id attempt=0
  id=$(start_project "$staging") || return 1
  while [ "$attempt" -lt 60 ]; do
    if docker exec "$id" kubectl --request-timeout=3s get --raw=/readyz >/dev/null 2>&1; then
      docker cp "$id:/etc/rancher/k3s/k3s.yaml" "$service.kubeconfig.tmp" || return 1
      mv "$service.kubeconfig.tmp" "$service.kubeconfig"
      return 0
    fi
    attempt=$((attempt + 1))
    sleep 2
  done
  return 1
}

discard_staged_container() {
  local id mounts
  id=$(project_container) || return 1
  [ -n "$id" ] || return 0
  mounts=$(docker inspect --format '{{range .Mounts}}{{println .Name}}{{end}}' "$id") || return 1
  if printf '%s\n' "$mounts" | grep -Fxq "$staging-data"; then
    quiesce_project
  fi
}

run_restore() {
  local previous rollback_backup=
  staging="$container_name-restore-$operation"
  previous=$(active_volume_prefix)
  if [ "$previous" = "$staging" ]; then return 0; fi
  restore_into_staging || return 1
  # The old volumes stay active until the staged Kubernetes API proves ready.
  quiesce_project || return 1
  if project_volumes_present "$previous"; then
    save_backup "$operation" "$previous" "$external_volumes" recovery || return 1
  fi
  verify_restored_api || return 1
  if [ "$previous_state" = stopped ]; then quiesce_project || return 1; fi
  if [ "$previous_state" = absent ]; then
    printf 'running\n' > "$service.request.restore"
    mv "$service.request.restore" "$service.request" || return 1
  fi
  if [ -f "$service.active" ]; then rollback_backup=$(project_rollback_backup) || return 1; fi
  set_project_active "$operation" "$(active_project_image)" "$rollback_backup" || return 1
  remove_project_volumes "$previous" || true
}

run_backup_operation() {
  if [ "$action" = scheduled ] && [ "$(date +%s)" -ge "$backup" ]; then
    set_backup_status failed "The backup missed its maintenance window."
    rm -f "$job"
    return
  fi
  set -o pipefail
  library="$BACKUP_ROOT/$suffix"
  if ! mkdir -p "$library"; then
    set_backup_status failed "The backup library is unavailable."
    rm -f "$job"
    return
  fi
  set_backup_status running
  previous_state=$(cat "$service.request" 2>/dev/null || printf absent)
  if [ "$action" != drill ]; then
    external_volumes=$(external_storage_count) || external_volumes=null
  fi
  if [ -z "${recipient:-}" ]; then
    set_backup_status failed "The backup encryption key is unavailable."
  elif [ "$action" = backup ] || [ "$action" = scheduled ]; then
    kind=manual
    if [ "$action" = scheduled ]; then kind=scheduled; fi
    if quiesce_project && save_backup "$operation" "$(active_volume_prefix)" "$external_volumes" "$kind"; then
      set_backup_status succeeded
    else
      set_backup_status failed "The cluster could not be copied. Check the controller and available disk space."
    fi
  elif [ "$action" = upgrade ] || [ "$action" = rollback ]; then
    if "run_$action"; then
      set_backup_status succeeded "The Kubernetes API and node passed readiness and version checks."
    else
      if [ -n "${staging:-}" ] && [ "$(active_volume_prefix)" != "$staging" ]; then
        discard_staged_container || return 1
        remove_project_volumes "$staging" || true
      fi
      set_backup_status failed "${upgrade_failure:-The cluster or approved target changed.} The original volumes were preserved."
    fi
  elif [ "$action" = drill ]; then
    if run_drill; then
      set_backup_status succeeded "The isolated Kubernetes API and copied local storage passed verification."
    else
      set_backup_status failed "The isolated restore drill did not pass. Check the runtime controller."
    fi
  elif run_restore; then
    set_backup_status succeeded "The restored Kubernetes API passed readiness checks."
  else
    if [ "$(active_volume_prefix)" != "${staging:-}" ] && [ -n "${staging:-}" ]; then
      # An extraction failure can occur before the old container is stopped.
      discard_staged_container || return 1
      remove_project_volumes "$staging" || true
    fi
    set_backup_status failed "The backup could not be restored. The previous cluster volumes were preserved."
  fi
  rm -f "$library/$operation.tar.gz.age.tmp" "$library/$operation.json.tmp" "$job"
}
