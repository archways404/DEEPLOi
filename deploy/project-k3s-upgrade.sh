# The target is an operator-configured Rancher k3s image pinned by digest.
# Validate the stored runtime image separately so ordinary resumes stay pinned.
valid_project_image() {
  printf '%s\n' "$1" | grep -Eq '^rancher/k3s:v[0-9]+\.[0-9]+\.[0-9]+-k3s[0-9]+@sha256:[0-9a-f]{64}$'
}

configure_upgrades() {
  printf '%s\n' "$BUNDLED_K3S_IMAGE" > project-default-image
  rm -f project-upgrade-target
  if valid_project_image "${DEPLJ_PROJECT_K3S_UPGRADE_IMAGE:-}"; then
    printf '%s\n' "$DEPLJ_PROJECT_K3S_UPGRADE_IMAGE" > project-upgrade-target
  fi
}

active_project_image() {
  local image
  if [ -f "$service.active" ]; then
    image=$(jq -er '.image' "$service.active") || return 1
  else
    image=$BUNDLED_K3S_IMAGE
  fi
  valid_project_image "$image" || return 1
  printf '%s\n' "$image"
}

active_project_generation() {
  local generation
  if [ -f "$service.active" ]; then
    generation=$(jq -er '.generation | strings' "$service.active") || return 1
  else
    generation=$(cat "$service.volumes" 2>/dev/null || true)
  fi
  if [ -n "$generation" ]; then uuid_valid "$generation" || return 1; fi
  printf '%s\n' "$generation"
}

project_rollback_backup() {
  jq -er '(.rollback_backup // .generation) | strings' "$service.active"
}

set_project_active() {
  valid_project_image "$2" || return 1
  jq -n --arg generation "$1" --arg image "$2" --arg rollback_backup "${3:-}" \
    '{generation:$generation,image:$image,rollback_backup:$rollback_backup}' > "$service.active.tmp" || return 1
  mv "$service.active.tmp" "$service.active"
}

remember_project_image() {
  local current generation
  if [ -f "$service.active" ]; then
    active_project_image >/dev/null && active_project_generation >/dev/null
    return
  fi
  generation=$(active_project_generation) || return 1
  if [ -n "$1" ]; then
    current=$(docker inspect --format '{{.Config.Image}}' "$1") || return 1
  else
    current=$BUNDLED_K3S_IMAGE
  fi
  set_project_active "$generation" "$current"
}

validate_upgrade_request() {
  # Both source and target are part of the approval. Restrict the wire format
  # here, then check the live configuration again immediately before use.
  case "$1" in
    *,*) valid_project_image "${1%,*}" && valid_project_image "${1#*,}" ;;
    *) return 1 ;;
  esac
}

project_k3s_version() {
  local tag=${1#rancher/k3s:}
  tag=${tag%@*}
  printf '%s+%s\n' "${tag%-k3s*}" "${tag##*-}"
}

read_rollback_request() {
  IFS=, read -r rollback_id rollback_digest current target <<EOF
$1
EOF
  [ "$1" = "$rollback_id,$rollback_digest,$current,$target" ] &&
    uuid_valid "$rollback_id" && printf '%s\n' "$rollback_digest" | grep -Eq '^[0-9a-f]{64}$' &&
    valid_project_image "$current" && valid_project_image "$target" && [ "$current" != "$target" ]
}

verify_project_version() {
  local id expected started attempt=0
  expected=$(project_k3s_version "$1")
  id=$(start_project "$staging" "$1") || return 1
  started=$(docker inspect --format '{{.State.StartedAt}}' "$id") || return 1
  while [ "$attempt" -lt 60 ]; do
    if docker exec "$id" kubectl --request-timeout=3s get --raw=/readyz >/dev/null 2>&1 &&
      docker exec "$id" kubectl --request-timeout=3s version -o json 2>/dev/null |
        jq -e --arg version "$expected" '.serverVersion.gitVersion == $version' >/dev/null &&
      docker exec "$id" kubectl --request-timeout=3s get nodes -o json 2>/dev/null |
        jq -e --arg version "$expected" '.items | length == 1 and
          .[0].status.nodeInfo.kubeletVersion == $version and
          (.[0].status.conditions | any(.type == "Ready" and .status == "True"))' >/dev/null &&
      docker exec "$id" kubectl --request-timeout=3s -n kube-node-lease get lease "$service" -o json 2>/dev/null |
        jq -e --arg started "$started" '.spec.renewTime[:19] > $started[:19]' >/dev/null; then
      docker cp "$id:/etc/rancher/k3s/k3s.yaml" "$service.kubeconfig.tmp" || return 1
      mv "$service.kubeconfig.tmp" "$service.kubeconfig"
      return
    fi
    if [ "$(docker inspect --format '{{.State.Running}}' "$id")" = false ]; then break; fi
    attempt=$((attempt + 1))
    sleep 2
  done
  return 1
}

version_change_has_space() {
  local sizes used available
  sizes=$(docker run --rm --network none --read-only --entrypoint /bin/sh \
    --mount "type=volume,source=$1-data,target=/data,readonly" \
    --mount "type=volume,source=$1-node,target=/node,readonly" \
    "$current" -ec '
      set -- /data/server /node
      if [ -d /data/storage ]; then set -- "$@" /data/storage; fi
      du -sk "$@"
    ') || return 1
  used=$(printf '%s\n' "$sizes" | awk 'NF {used += $1} END {if (used > 0) printf "%.0f", used}') || return 1
  available=$(df -Pk "$BACKUP_ROOT" | awk 'NR == 2 {print $4}') || return 1
  case "$used:$available" in :*|*:|*[!0-9:]*) return 1 ;; esac
  [ "$available" -ge "$((used * 3 + 524288))" ]
}

verify_candidate_image() {
  local actual expected
  # The exact image may already be available when a registry is down.
  if ! docker image inspect "$1" >/dev/null 2>&1; then
    docker pull "$1" >/dev/null || return 1
  fi
  expected=$(project_k3s_version "$1")
  actual=$(docker run --rm --network none "$1" --version | awk 'NR == 1 {print $3}') || return 1
  [ "$actual" = "$expected" ]
}

activate_version() {
  set_project_active "$operation" "$1" "${3:-}" || return 1
  # Keep the source volumes if either the archive or the switch cannot be synced.
  if sync -f "$BACKUP_ROOT" && sync -f .; then
    remove_project_volumes "$2" || true
  fi
}

run_upgrade() {
  local current target previous
  current=${backup%,*}
  target=${backup#*,}
  staging="$container_name-restore-$operation"
  previous=$(active_volume_prefix) || return 1
  if [ "$previous" = "$staging" ] && [ "$(active_project_image)" = "$target" ]; then return 0; fi
  [ "$previous_state" = running ] || return 1
  [ "$current" = "$(active_project_image)" ] || return 1
  [ "$target" = "$(cat project-upgrade-target 2>/dev/null)" ] || return 1
  upgrade_failure="The reviewed image could not be verified and pulled."
  set_backup_status running "Checking the reviewed image and storage space."
  verify_candidate_image "$target" || return 1

  upgrade_failure="The host could not reserve enough storage for the recovery copy and staged cluster."
  project_volumes_present "$previous" && version_change_has_space "$previous" || return 1

  upgrade_failure="The pre-upgrade recovery copy could not be completed."
  set_backup_status running "Stopping the cluster and creating its encrypted recovery copy."
  # On retry after interruption the copied candidate may still be running.
  discard_staged_container || return 1
  quiesce_project || return 1
  save_backup "$operation" "$previous" "$external_volumes" pre-upgrade || return 1
  backup=$operation
  restore_into_staging || return 1
  upgrade_failure="The candidate did not pass API, version, or node readiness checks."
  set_backup_status running "Starting the candidate and checking its version and readiness."
  verify_project_version "$target" || return 1
  activate_version "$target" "$previous" "$operation"
}

run_rollback() {
  local rollback_id rollback_digest current target previous
  read_rollback_request "$backup" || return 1
  staging="$container_name-restore-$operation"
  previous=$(active_volume_prefix) || return 1
  if [ "$previous" = "$staging" ] && [ "$(active_project_image)" = "$target" ]; then return 0; fi
  case "$previous_state" in running|stopped) ;; *) return 1 ;; esac
  [ "$current" = "$(active_project_image)" ] || return 1
  [ "$rollback_id" = "$(project_rollback_backup)" ] || return 1

  upgrade_failure="The reviewed rollback image or storage space could not be verified."
  set_backup_status running "Checking the previous k3s image and storage space."
  verify_candidate_image "$target" || return 1
  project_volumes_present "$previous" && version_change_has_space "$previous" || return 1

  upgrade_failure="The reviewed pre-upgrade copy could not be verified and staged."
  set_backup_status running "Verifying and staging the pre-upgrade copy."
  backup=$rollback_id
  jq -e --arg digest "$rollback_digest" '.kind == "pre-upgrade" and .sha256 == $digest' \
    "$library/$backup.json" >/dev/null || return 1
  restore_into_staging "$target" "$rollback_digest" || return 1

  upgrade_failure="The current cluster could not be saved before rollback."
  set_backup_status running "Stopping the cluster and saving an encrypted copy of its current state."
  quiesce_project || return 1
  save_backup "$operation" "$previous" "$external_volumes" pre-rollback || return 1

  upgrade_failure="The rollback candidate did not pass API, version, or node readiness checks."
  set_backup_status running "Starting the rollback candidate and checking its version and readiness."
  verify_project_version "$target" || return 1
  if [ "$previous_state" = stopped ]; then quiesce_project || return 1; fi
  activate_version "$target" "$previous"
}
