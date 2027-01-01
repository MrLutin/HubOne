#!/usr/bin/env bash
# Exercise the published image's real non-root HTTPS/mDNS startup contract.
set -euo pipefail
image="${1:?usage: test_docker.sh IMAGE}"
container="hubone-https-smoke-$$"
workdir="$(mktemp -d)"
volume="${container}-data"
cleanup() {
  docker inspect "$container" --format 'state={{.State.Status}} exit={{.State.ExitCode}} oom={{.State.OOMKilled}} error={{.State.Error}}' 2>/dev/null || true
  docker top "$container" -eo pid,stat,comm 2>/dev/null || true
  docker logs "$container" 2>/dev/null || true
  docker rm -f "$container" >/dev/null 2>&1 || true
  docker volume rm "$volume" >/dev/null 2>&1 || true
  rm -rf "$workdir"
}
trap cleanup EXIT
admin_password="$(openssl rand -hex 32)"

docker run --detach --name "$container" --init --network host \
  --cap-drop ALL --cap-add NET_BIND_SERVICE --read-only --tmpfs /tmp \
  --volume "$volume:/var/lib/hubone" \
  --env HUBONE_BIND=0.0.0.0:443 \
  --env HUBONE_LOCAL_HTTP_BIND=off \
  --env HUBONE_TLS_ENABLED=true --env HUBONE_MDNS_ENABLED=true \
  --env HUBONE_HOSTNAME=hubone.local \
  --env HUBONE_PUBLIC_URL=https://hubone.local \
  --env HUBONE_ADMIN_PASSWORD="$admin_password" \
  "$image" >/dev/null

curl --noproxy '*' --insecure --fail --silent --show-error \
  --retry 60 --retry-delay 1 --retry-connrefused --max-time 5 \
  https://127.0.0.1/api/health > "$workdir/health.json"
grep -F '"status":"ok"' "$workdir/health.json"

docker exec "$container" sh -c '
  for status in /proc/[0-9]*/status; do
    if grep -q "^Name:[[:space:]]*hubone$" "$status"; then
      cat "$status"
      exit 0
    fi
  done
  exit 1
' > "$workdir/status"
grep -E '^Uid:[[:space:]]+10001[[:space:]]+10001[[:space:]]+10001[[:space:]]+10001$' "$workdir/status"
for field in CapInh CapPrm CapEff CapBnd CapAmb; do
  grep -E "^${field}:[[:space:]]+0000000000000400$" "$workdir/status"
done
grep -E '^NoNewPrivs:[[:space:]]+1$' "$workdir/status"

curl --noproxy '*' --insecure --fail --silent --show-error \
  https://127.0.0.1/api/setup/root-ca.cer > "$workdir/ca.cer"
openssl x509 -inform DER -in "$workdir/ca.cer" -out "$workdir/ca.pem"
curl --noproxy '*' --fail --silent --show-error --cacert "$workdir/ca.pem" \
  --resolve hubone.local:443:127.0.0.1 https://hubone.local/api/health
for path in / /admin; do
  curl --noproxy '*' --fail --silent --show-error --cacert "$workdir/ca.pem" \
    --resolve hubone.local:443:127.0.0.1 "https://hubone.local$path" >/dev/null
done

# A deployment must retain the same CA, server certificate and private key.
docker exec "$container" sh -c 'sha256sum /var/lib/hubone/pki/*' > "$workdir/identity-before"
docker restart "$container" >/dev/null
curl --noproxy '*' --fail --silent --show-error --cacert "$workdir/ca.pem" \
  --retry 60 --retry-delay 1 --retry-connrefused --max-time 5 \
  --resolve hubone.local:443:127.0.0.1 https://hubone.local/api/health >/dev/null
docker exec "$container" sh -c 'sha256sum /var/lib/hubone/pki/*' > "$workdir/identity-after"
cmp "$workdir/identity-before" "$workdir/identity-after"

# The image must contain the pinned CLI and boot its actual app-server without an API key.
docker exec "$container" /usr/local/bin/codex --version | grep -Fx 'codex-cli 0.180.0'
docker exec "$container" test -x /usr/local/bin/codex-code-mode-host
HUBONE_SMOKE_ADMIN_PASSWORD="$admin_password" python3 - "$workdir/ca.pem" <<'PYTEST'
import json, os, ssl, sys, urllib.request
context = ssl.create_default_context(cafile=sys.argv[1])
# Keep hostname verification; hubone.local resolves to the runner only for this connection.
import socket
original = socket.getaddrinfo
socket.getaddrinfo = lambda host, *args, **kwargs: original('127.0.0.1' if host == 'hubone.local' else host, *args, **kwargs)
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), urllib.request.HTTPSHandler(context=context))
base = 'https://hubone.local'
request = urllib.request.Request(base+'/api/admin/login', data=json.dumps({'password':os.environ['HUBONE_SMOKE_ADMIN_PASSWORD']}).encode(), headers={'Content-Type':'application/json'})
token = json.load(opener.open(request))['token']
headers = {'Authorization':'Bearer '+token}
try:
    status = json.load(opener.open(urllib.request.Request(base+'/api/admin/codex', headers=headers), timeout=55))
    assert status['available'] is True, status
    assert status['connected'] is False
finally:
    opener.open(urllib.request.Request(base+'/api/admin/logout', data=b'', headers=headers)).close()
print('PASS: packaged Codex app-server initializes with isolated credentials')
PYTEST

# Initialization alone misses AGENTS.md filesystem sandbox failures on Linux.
python3 deploy/test_codex_packaged.py "$container"
