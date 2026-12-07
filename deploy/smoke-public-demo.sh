#!/usr/bin/env bash
set -euo pipefail

repo_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
export DEPLJ_DEMO_IMAGE="${1:?Usage: bash deploy/smoke-public-demo.sh IMAGE}"
export DEPLJ_DEMO_PORT=0
export DEPLJ_DEMO_BIND_ADDRESS=127.0.0.1
export DEPLJ_DEMO_PUBLIC_URL=https://demo.example.test

compose=(docker compose --env-file /dev/null
    -p "deplj-public-demo-$$-$RANDOM"
    -f "$repo_root/compose.demo.yaml")
request=(curl -sS --noproxy '*' --max-time 10)

cleanup() {
    local status=$?
    if (( status != 0 )); then
        "${compose[@]}" logs --no-color >&2 || true
    fi
    "${compose[@]}" down --volumes >&2 || true
}
trap cleanup EXIT

"${compose[@]}" up -d --wait --wait-timeout 90
url="http://$("${compose[@]}" port deplj-demo 8080)"
container=$("${compose[@]}" ps -q deplj-demo)
docker inspect "$container" | jq -e '
    .[0] | .Config.User == "65532:65532" and .HostConfig.ReadonlyRootfs
    and (.HostConfig.Privileged == false) and all(.Mounts[]; .Type == "tmpfs")
'

"${request[@]}" --fail "$url/health/ready" | jq -e '.status == "ready" and .database and .worker == false'
"${request[@]}" --fail "$url/api/bootstrap" | jq -e '.configured and .demo_mode and .public_demo'
"${request[@]}" --fail -X POST "$url/api/demo/session" | jq -e '.user.role == "visitor" and .csrf_token == null'
"${request[@]}" --fail -X POST -D - -o /dev/null "$url/api/demo/session" | awk 'tolower($1) == "set-cookie:" { found=1 } END { exit found }'
"${request[@]}" --fail "$url/api/dashboard" | jq -e '(.project_groups | length > 0) and (.recent_releases | length > 0)'
"${request[@]}" --fail "$url/api/traffic" | jq -e '(.recent | length > 0) and all(.recent[]; .id | startswith("demo-request-"))'

check_blocked() {
    local method=$1 path=$2 status
    status=$("${request[@]}" -o /dev/null -w '%{http_code}' -X "$method" \
        -H 'Content-Type: application/json' --data '{}' "$url/api$path")
    if [[ "$status" != 403 && "$status" != 404 ]]; then
        printf 'Expected the public demo to block %s %s, got %s\n' "$method" "$path" "$status" >&2
        return 1
    fi
}

check_blocked POST /setup
check_blocked POST /auth/login
check_blocked POST /demo/action
check_blocked POST /updates/apply
check_blocked POST /projects/demo-project-web/releases
check_blocked POST /releases/demo-release-candidate/promote
check_blocked POST /clusters
check_blocked POST /clusters/demo-cluster-edge/applications/apply
check_blocked POST /secrets
check_blocked POST /integrations
check_blocked POST /webhooks/github/demo-project-web
check_blocked POST /backups/database
