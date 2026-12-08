#!/usr/bin/env bash
set -euo pipefail

export PATH=/usr/sbin:/usr/bin:/sbin:/bin:/usr/local/sbin:/usr/local/bin
umask 077

fail() { printf 'DEEPLOi Full: %s\n' "$*" >&2; exit 1; }

usage() {
    printf 'Usage: %s [--check | --prepare-restore] HOST_IPV4 [HTTPS_ORIGIN]\n' "${0##*/}"
    printf 'Check or install DEEPLOi Full on a clean Linux host. The owner reviews the k3s install in the console.\n'
}

check_only=false
prepare_restore=false
case "${1:-}" in
    --help|-h) usage; exit 0 ;;
    --check) check_only=true; shift ;;
    --prepare-restore) prepare_restore=true; shift ;;
esac
if (( $# < 1 || $# > 2 )); then usage >&2; exit 64; fi

host_ipv4=$1
public_url=${2:-http://127.0.0.1:8080}
[[ "$host_ipv4" =~ ^[0-9]{1,3}(\.[0-9]{1,3}){3}$ && "$host_ipv4" != 127.* ]] ||
    fail 'Provide a non-loopback IPv4 address assigned to this host.'
if [[ "$public_url" != http://127.0.0.1:8080 && ! "$public_url" =~ ^https://[a-zA-Z0-9][a-zA-Z0-9.-]*(:[0-9]+)?/?$ ]]; then
    fail 'Provide an HTTPS origin such as https://deploy.example.com, or omit it for local access.'
fi
[[ "$(uname -s)/$(uname -m)" == Linux/x86_64 ]] || fail 'The Full preview bundle requires Linux AMD64.'
for command in curl flock git ip openssl runuser sha256sum ss systemctl; do
    command -v "$command" >/dev/null || fail "Install the host prerequisite providing $command."
done

bundle=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
helper="$bundle/bin/deplj-host-helper"
[[ -x "$helper" && -x "$bundle/bin/deplj" && -f "$bundle/frontend/dist/index.html" ]] ||
    fail 'Run this script from an exported full-preview bundle.'
[[ -f "$bundle/deploy/full/deplj.service" && -f "$bundle/deploy/full/deplj-host-helper.service" ]] ||
    fail 'The Full service files are missing from the bundle.'
(cd "$bundle" && sha256sum --check deploy/full/bundle.sha256)
shopt -s nullglob
artifacts=("$bundle"/artifacts/k3s-*-linux-amd64)
(( ${#artifacts[@]} == 1 )) || fail 'The bundle must contain exactly one pinned k3s artifact.'

if [[ "$check_only" == false ]]; then
    (( EUID == 0 )) || fail 'Run the installer with sudo.'
    exec 9>/run/deplj-full-install.lock
    flock -n 9 || fail 'Another DEEPLOi Full installer is running.'
fi

"$helper" preflight
ip -o -4 addr show scope global | awk -v expected="$host_ipv4" '
    { split($4, address, "/"); if (address[1] == expected) found=1 }
    END { exit !found }
' || fail 'The provided IPv4 address is not assigned to a host interface.'
listeners=$(ss -H -ltn 'sport = :8080') || fail 'Could not inspect the console port.'
[[ -z "$listeners" ]] || fail 'TCP port 8080 is already in use.'

install_paths=(
    /etc/deplj /opt/deplj /var/lib/deplj /var/lib/deplj-host
    /usr/local/bin/deplj /usr/local/libexec/deplj-host-helper
    /etc/systemd/system/deplj.service /etc/systemd/system/deplj-host-helper.service
)
for path in "${install_paths[@]}"; do
    [[ ! -e "$path" && ! -L "$path" ]] || fail "A DEEPLOi installation already uses $path."
done
if getent passwd deplj >/dev/null || getent group deplj >/dev/null; then
    fail 'A deplj service user or group already exists.'
fi
if [[ "$check_only" == true ]]; then
    printf 'DEEPLOi Full bundle and target host passed the installation checks.\n'
    exit 0
fi

created_paths=()
created_user=false
created_group=false
cleanup() {
    local status=$?
    if (( status != 0 )); then
        if (( ${#created_paths[@]} )); then rm -rf -- "${created_paths[@]}"; fi
        if [[ "$created_user" == true ]]; then userdel deplj; fi
        if [[ "$created_group" == true ]]; then groupdel deplj; fi
    fi
}
trap cleanup EXIT

groupadd --system deplj
created_group=true
useradd --system --gid deplj --home-dir /var/lib/deplj --shell /usr/sbin/nologin deplj
created_user=true

for directory in /etc/deplj /opt/deplj /var/lib/deplj-host; do
    mkdir -- "$directory"
    created_paths+=("$directory")
done
chmod 0755 /opt/deplj
install -d -m 0755 /opt/deplj/bin /opt/deplj/frontend/dist /usr/local/bin /usr/local/libexec
install -d -o root -g deplj -m 0700 /var/lib/deplj-host/artifacts
# Preserve the packaged frontend tree while keeping every directory traversable by the service user.
cp -R -- "$bundle/frontend/dist/." /opt/deplj/frontend/dist/
chmod -R a+rX /opt/deplj/frontend/dist
install -m 0755 "$bundle/deploy/full/pin-k3s-metrics-server.sh" /opt/deplj/bin/
install -m 0755 "$bundle/bin/kubectl" /opt/deplj/bin/kubectl
install -m 0600 "${artifacts[0]}" /var/lib/deplj-host/artifacts/

created_paths+=(/usr/local/bin/deplj)
install -m 0755 "$bundle/bin/deplj" /usr/local/bin/deplj
created_paths+=(/usr/local/libexec/deplj-host-helper)
install -m 0755 "$helper" /usr/local/libexec/deplj-host-helper

printf '{"allowed_uid":%s}\n' "$(id -u deplj)" >/etc/deplj/host-helper.json
printf 'DEPLJ_PUBLIC_URL=%s\nDEPLJ_HOST_ADDRESS=%s\n' "${public_url%/}" "$host_ipv4" >/etc/deplj/deplj.env
if [[ "$prepare_restore" == true ]]; then
    touch /etc/deplj/restore-in-progress
else
    openssl rand -hex 32 >/etc/deplj/setup-token
    openssl rand -base64 32 >/etc/deplj/master-key
fi

for unit in deplj-host-helper.service deplj.service; do
    destination="/etc/systemd/system/$unit"
    created_paths+=("$destination")
    install -m 0644 "$bundle/deploy/full/$unit" "$destination"
done

if [[ "$prepare_restore" == true ]]; then
    systemctl daemon-reload
    printf 'DEEPLOi Full files installed for offline recovery. Services are disabled.\n'
    exit 0
fi

systemctl daemon-reload
# The services can create durable state once started. Keep the installation available for repair.
trap - EXIT
if ! systemctl enable --now deplj-host-helper.service deplj.service; then
    fail 'Service files and credentials were installed. Check systemctl status deplj.service deplj-host-helper.service.'
fi
if ! curl --silent --show-error --fail --retry 8 --retry-connrefused --retry-delay 1 --max-time 2 \
    http://127.0.0.1:8080/health/ready >/dev/null ||
    ! runuser -u deplj -- /usr/local/libexec/deplj-host-helper request status >/dev/null; then
    fail 'The services were started, but readiness or helper access failed. Check journalctl -u deplj -u deplj-host-helper.'
fi
printf 'DEEPLOi Full is listening on http://127.0.0.1:8080. Open %s to begin owner setup.\n' "$public_url"
printf 'Read the first-run token on the host with sudo cat /etc/deplj/setup-token.\n'
