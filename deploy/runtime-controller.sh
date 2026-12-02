#!/bin/sh
set -eu

project=$(docker inspect --format '{{index .Config.Labels "com.docker.compose.project"}}' "$HOSTNAME")
test -n "$project"
cd /run/deplj-runtimes
umask 077

uuid_valid() {
  printf '%s' "$1" | grep -Eq '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'
}

. /opt/deplj/bin/project-k3s-backups.sh
. /opt/deplj/bin/project-k3s-drill.sh
. /opt/deplj/bin/project-k3s-upgrade.sh
configure_upgrades
configure_backups
backup_pid=

project_children() {
  docker ps -aq --filter "label=io.deplj.bundle=$project" --filter "label=io.deplj.project-k3s"
}

remove_children() {
  if [ -n "$backup_pid" ]; then kill "$backup_pid" 2>/dev/null || true; fi
  rm -f project-backup-image project-default-image project-upgrade-target
  # Compose owns the network. Volume names stay stable when the containers are recreated.
  project_children | xargs -r docker rm -f >/dev/null
  docker ps -aq --filter "label=io.deplj.bundle=$project" --filter "label=io.deplj.drill" | xargs -r docker rm -f >/dev/null
  rm -f project-k3s-*.kubeconfig project-k3s-*.kubeconfig.tmp
}
trap 'remove_children; exit 0' TERM INT

write_state() {
  printf '%s\n' "$2" > "$1.state.tmp"
  mv "$1.state.tmp" "$1.state"
}

remove_project_volumes() {
  local name volumes volume
  name=$1
  volumes=$(docker volume ls -q --filter "name=$name-") || return 1
  for volume in "$name-data" "$name-node"; do
    if printf '%s\n' "$volumes" | grep -Fxq "$volume"; then
      docker volume rm "$volume" >/dev/null || return 1
    fi
  done
}

reconcile_container() {
  service=$1
  container=$2
  desired=$3
  if ! running=$(docker inspect --format '{{.State.Running}}' "$container"); then
    write_state "$service" unavailable
    return
  fi
  case "$desired:$running" in
    running:false)
      docker start "$container" >/dev/null || { write_state "$service" failed; return; }
      ;;
    stopped:true)
      docker stop "$container" >/dev/null || { write_state "$service" failed; return; }
      ;;
  esac
  case "$(docker inspect --format '{{.State.Running}}' "$container")" in
    true) write_state "$service" running ;;
    false) write_state "$service" stopped ;;
    *) write_state "$service" unavailable ;;
  esac
}

capacity_checked=0

observe_capacity() {
  local now disk memory
  now=$(date +%s)
  [ "$((now - capacity_checked))" -ge 30 ] || return 0
  capacity_checked=$now

  disk=$(df -Pk /run/deplj-runtimes | awk 'NR == 2 && $2 ~ /^[0-9]+$/ && $4 ~ /^[0-9]+$/ {printf "%.0f %.0f", $2 * 1024, $4 * 1024}')
  memory=$(awk '
    /^MemTotal:/ {total = $2}
    /^MemAvailable:/ {available = $2}
    END {if (total > 0 && available ~ /^[0-9]+$/) printf "%.0f %.0f", total * 1024, available * 1024}
  ' /proc/meminfo)
  if [ -z "$disk" ] || [ -z "$memory" ]; then
    rm -f bundled-host.capacity
    return 0
  fi
  printf '%s %s %s\n' "$now" "$disk" "$memory" > bundled-host.capacity.tmp
  mv bundled-host.capacity.tmp bundled-host.capacity
}

while true; do
  observe_capacity
  for service in runtime-docker runtime-k3s; do
    ids=$(docker ps -aq --filter "label=com.docker.compose.project=$project" --filter "label=com.docker.compose.service=$service")
    case "$ids" in
      ''|*[!0-9a-f]*) write_state "$service" unavailable ;;
      *) reconcile_container "$service" "$ids" "$(cat "$service.request" 2>/dev/null || true)" ;;
    esac
  done

  if [ -z "$backup_pid" ] || ! kill -0 "$backup_pid" 2>/dev/null; then
    backup_pid=
    for job in project-k3s-*.backup.request; do
      [ -f "$job" ] || continue
      service=${job%.backup.request}
      suffix=${service#project-k3s-}
      uuid_valid "$suffix" || continue
      read -r action operation backup < "$job" || continue
      uuid_valid "$operation" || continue
      case "$action" in
        backup) [ -z "$backup" ] || continue ;;
        scheduled) printf '%s' "$backup" | grep -Eq '^[0-9]{1,12}$' || continue ;;
        restore) uuid_valid "$backup" || continue ;;
        drill) uuid_valid "$backup" || continue ;;
        upgrade) validate_upgrade_request "$backup" || continue ;;
        rollback) (read_rollback_request "$backup") || continue ;;
        *) continue ;;
      esac
      container_name="$project-$service"
      (run_backup_operation) &
      backup_pid=$!
      break
    done
  fi

  for marker in project-k3s-*.backup.prune; do
    [ -f "$marker" ] || continue
    scope=${marker%.backup.prune}
    old_id=${scope##*.}
    service=${scope%.*}
    group=${service#project-k3s-}
    uuid_valid "$group" && uuid_valid "$old_id" || continue
    [ ! -f "$service.backup.request" ] || continue
    archived="$BACKUP_ROOT/$group/$old_id"
    if [ ! -f "$archived.json" ] || jq -e --arg id "$old_id" --arg group "$group"       '.kind == "scheduled" and .id == $id and .project_id == $group' "$archived.json" >/dev/null; then
      rm -f "$archived.tar.gz.age" "$archived.json" "$marker"
    fi
  done

  for request in project-k3s-*.request; do
    [ -f "$request" ] || continue
    service=${request%.request}
    suffix=${service#project-k3s-}
    uuid_valid "$suffix" || continue
    [ ! -f "$service.backup.request" ] || continue
    desired=$(cat "$request")
    case "$desired" in running|stopped|deleted) ;; *) continue ;; esac
    ids=$(docker ps -aq --filter "label=io.deplj.bundle=$project" --filter "label=io.deplj.project-k3s=$suffix")
    case "$ids" in
      *[!0-9a-f]*) write_state "$service" unavailable; continue ;;
    esac
    container_name="$project-$service"
    if [ "$desired" = stopped ] || [ "$desired" = deleted ]; then
      if [ -n "$ids" ]; then
        # Releasing the container also releases its private network endpoint.
        # The next start uses the same server and node volumes.
        docker stop "$ids" >/dev/null || true
        if ! docker rm -f "$ids" >/dev/null; then
          if [ "$desired" = deleted ]; then
            write_state "$service" delete_failed
          else
            write_state "$service" failed
          fi
          continue
        fi
      fi
      rm -f "$service.kubeconfig" "$service.kubeconfig.tmp"
      if [ "$desired" = deleted ]; then
        if prefix=$(active_volume_prefix) && remove_project_volumes "$prefix"; then
          # Clear the request last. Its presence keeps starts and registration blocked.
          rm -f "$service.state" "$service.volumes" "$service.active" "$request"
        else
          write_state "$service" delete_failed
        fi
      else
        write_state "$service" stopped
      fi
      continue
    fi
    remember_project_image "$ids" || { write_state "$service" failed; continue; }
    if [ -z "$ids" ]; then
      rm -f "$service.kubeconfig" "$service.kubeconfig.tmp"
      write_state "$service" provisioning
      ids=$(start_project "$(active_volume_prefix)") || {
        write_state "$service" failed
        continue
      }
    fi
    reconcile_container "$service" "$ids" "$desired"
    if [ "$(cat "$service.state")" = running ]; then
      if [ ! -s "$service.kubeconfig" ] &&
        (docker exec "$ids" kubectl --request-timeout=3s get namespace deplj-project >/dev/null 2>&1 ||
          docker exec "$ids" kubectl --request-timeout=3s create namespace deplj-project >/dev/null 2>&1) &&
        docker cp "$ids:/etc/rancher/k3s/k3s.yaml" "$service.kubeconfig.tmp" 2>/dev/null; then
        mv "$service.kubeconfig.tmp" "$service.kubeconfig"
      fi
    else
      rm -f "$service.kubeconfig" "$service.kubeconfig.tmp"
    fi
  done
  sleep 2
done
