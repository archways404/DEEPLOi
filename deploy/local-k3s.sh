#!/bin/sh
set -eu

docker_local() {
  DOCKER_CONTEXT= docker --host unix:///var/run/docker.sock "$@"
}

self=$(docker_local inspect --format '{{.Id}}' "$HOSTNAME")
project=$(docker_local inspect --format '{{with index .Config.Labels "com.docker.compose.project"}}{{.}}{{end}}' "$self")
volume=$(docker_local inspect --format '{{range .Mounts}}{{if and (eq .Destination "/var/lib/deplj") (eq .Type "volume")}}{{.Name}}{{end}}{{end}}' "$self")
test -n "$project" && test -n "$volume" || { echo "Local k3s requires a Compose service with a named DEPLj data volume." >&2; exit 1; }

identity=$(printf '%s\n%s\n' "$project" "$volume" | sha256sum | cut -c1-32)
name="deplj-k3s-$identity"
network="$name-network"
owner="io.deplj.local-k3s=$identity"
template='{{index .Labels "io.deplj.local-k3s"}}'

# Stop and remove only this installation's container. Its data and node
# identity volumes are retained, so Start can bring back the same cluster.
case "${1:-start}" in
  stop|remove)
    existing=$(docker_local ps -a --filter "name=^/$name$" --format '{{.Names}}')
    if [ "$existing" = "$name" ]; then
      test "$(docker_local container inspect --format '{{index .Config.Labels "io.deplj.local-k3s"}}' "$name")" = "$identity"
      if [ "$(docker_local container inspect --format '{{.State.Running}}' "$name")" = true ]; then
        docker_local stop "$name" >/dev/null
      fi
      if [ "$1" = remove ]; then
        docker_local container rm "$name" >/dev/null
      fi
    fi
    printf '%s\n' "$name"
    exit 0
    ;;
  start) ;;
  *) exit 2 ;;
esac

# Fail closed on collisions. These resources intentionally outlive a Compose redeploy.
if ! docker_local network inspect "$network" >/dev/null 2>&1; then
  docker_local network create --label "$owner" "$network" >/dev/null
fi
test "$(docker_local network inspect --format "$template" "$network")" = "$identity"
if ! docker_local network inspect --format '{{range $id, $_ := .Containers}}{{println $id}}{{end}}' "$network" | grep -Fxq "$self"; then
  docker_local network connect --gw-priority=-1 "$network" "$self"
fi

for suffix in data node; do
  target="$name-$suffix"
  if ! docker_local volume inspect "$target" >/dev/null 2>&1; then
    docker_local volume create --label "$owner" "$target" >/dev/null
  fi
  test "$(docker_local volume inspect --format "$template" "$target")" = "$identity"
done

image=rancher/k3s:v1.37.2-k3s1@sha256:21ea6e0fac4e3930c2ce8aa40ddd41a8b18cb3e9a0222c030dc005e7e88c4332
if ! docker_local container inspect "$name" >/dev/null 2>&1; then
  docker_local create --name "$name" --hostname "$name" --label "$owner" \
    --network "$network" --privileged --restart unless-stopped --stop-timeout 30 \
    --mount "type=volume,source=$name-data,target=/var/lib/rancher/k3s" \
    --mount "type=volume,source=$name-node,target=/etc/rancher/node" \
    --entrypoint /bin/sh "$image" -ec "$(cat /opt/deplj/bin/project-k3s-start.sh)" -- "$name" >/dev/null
fi
test "$(docker_local container inspect --format '{{index .Config.Labels "io.deplj.local-k3s"}}' "$name")" = "$identity"
if [ "$(docker_local container inspect --format '{{.State.Running}}' "$name")" != true ]; then
  docker_local start "$name" >/dev/null
fi

# Stdout is consumed privately by DEPLj. No credential appears in arguments or logs.
config=$(docker_local exec "$name" cat /etc/rancher/k3s/k3s.yaml)
printf '%s\n' "$name"
printf '%s\n' "$config" | sed "s#https://127.0.0.1:6443#https://$name:6443#"
