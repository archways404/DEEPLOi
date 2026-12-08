#!/usr/bin/env bash
set -euo pipefail

repo_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
export DEPLJ_IMAGE="${1:?Usage: bash deploy/smoke-connect-image.sh IMAGE}"
export DEPLJ_PUBLIC_URL=http://127.0.0.1:8080
export DEPLJ_HOST_ADDRESS=127.0.0.1
export DEPLJ_DOCKER_BIND_ADDRESS=0.0.0.0
export DEPLJ_PORT_RANGE=23000-23009
export DEPLJ_PUBLISH_ADDRESS=127.0.0.1
export DEPLJ_PUBLISH_PORT=0
DEPLJ_MASTER_KEY=$(openssl rand -base64 32)
DEPLJ_SETUP_TOKEN=$(openssl rand -hex 32)
owner_password=$(openssl rand -hex 24)
export DEPLJ_MASTER_KEY DEPLJ_SETUP_TOKEN

compose=(docker compose --env-file /dev/null
    -p "deplj-smoke-$$-$RANDOM"
    -f "$repo_root/deploy/portainer/compose.yaml")
request=(curl -fsS --noproxy '*' --max-time 10)

cleanup() {
    local status=$?
    if (( status != 0 )); then
        "${compose[@]}" logs --no-color >&2 || true
    fi
    "${compose[@]}" down --volumes >&2 || true
}
trap cleanup EXIT

"${compose[@]}" up -d --wait --wait-timeout 90
url="http://$("${compose[@]}" port deplj 8080)"
"${request[@]}" "$url/" | grep -F '<title>DEEPLOi</title>' >/dev/null
"${request[@]}" "$url/health/ready" | jq -e '.database and .worker'
"${request[@]}" "$url/api/bootstrap" | jq -e --arg version "${2:-}" '
    .product == "DEEPLOi" and .configured == false and .demo_mode == false
    and ($version == "" or .version == $version)
    and .public_url == "http://127.0.0.1:8080"
    and .defaults == {"host_address":"127.0.0.1","port_start":23000,"port_end":23009}
'

jq -n --arg token "$DEPLJ_SETUP_TOKEN" --arg password "$owner_password" '
    {setup_token: $token, username: "smoke-owner", password: $password}
' | "${request[@]}" -H 'Content-Type: application/json' --data-binary @- "$url/api/setup" \
    | jq -e '.user.role == "owner"'

"${compose[@]}" up -d --force-recreate --wait --wait-timeout 90
url="http://$("${compose[@]}" port deplj 8080)"
"${request[@]}" "$url/api/bootstrap" | jq -e '.configured == true'
