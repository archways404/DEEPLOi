# Run inside the single-node k3s container with the project hostname as $1.
# A portable backup retains the original Node record. K3s needs its InternalIP
# to exist on the new host before the network policy controller starts.
node=$1
state=/var/lib/rancher/k3s
address_file="$state/.deplj-node-ip"
address=$(ip -4 -o addr show dev eth0 | awk 'NR == 1 {sub(/\/.*/, "", $4); print $4}')
case "$address" in ''|*[!0-9.]*) exit 1 ;; esac

if [ -s "$state/server/db/state.db" ] &&
  [ "$address" != "$(cat "$address_file" 2>/dev/null || true)" ]; then
  k3s server --disable-agent --disable-scheduler --disable-controller-manager \
    --disable-cloud-controller --disable=traefik,servicelb --bind-address=127.0.0.1 \
    --tls-san="$node" &
  repair_pid=$!
  stop_repair() {
    kill "$repair_pid" 2>/dev/null || true
    wait "$repair_pid" 2>/dev/null || true
  }
  trap stop_repair EXIT
  trap 'exit 1' INT TERM
  attempts=0
  until nodes=$(kubectl --request-timeout=3s get nodes -o name 2>/dev/null); do
    kill -0 "$repair_pid" || exit 1
    attempts=$((attempts + 1))
    [ "$attempts" -lt 60 ] || exit 1
    sleep 2
  done
  case "$nodes" in
    "node/$node")
      reported=$(kubectl --request-timeout=10s get node "$node" \
        -o 'jsonpath={.status.addresses[?(@.type=="InternalIP")].address}')
      if [ "$reported" != "$address" ]; then
        patch="{\"status\":{\"addresses\":[{\"type\":\"InternalIP\",\"address\":\"$address\"},{\"type\":\"Hostname\",\"address\":\"$node\"}]}}"
        kubectl --request-timeout=10s patch node "$node" --subresource=status --type=merge -p "$patch"
        printf 'Updated the dedicated node address from %s to %s.\n' "$reported" "$address"
      fi ;;
    '') ;;
    *) printf '%s\n' 'Cannot repair the address of an unexpected k3s node.' >&2; exit 1 ;;
  esac
  stop_repair
  trap - EXIT INT TERM
fi

printf '%s\n' "$address" > "$address_file.tmp"
mv "$address_file.tmp" "$address_file"
if [ -n "${2:-}" ]; then
  /bin/sh -c "$2" &
fi
exec k3s server --disable=traefik,servicelb --tls-san="$node" --node-ip="$address"
