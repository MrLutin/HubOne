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

docker run --detach --name "$container" --init --network host \
  --cap-drop ALL --cap-add NET_BIND_SERVICE --read-only --tmpfs /tmp \
  --volume "$volume:/var/lib/hubone" \
  --env HUBONE_BIND=0.0.0.0:443 \
  --env HUBONE_LOCAL_HTTP_BIND=off \
  --env HUBONE_TLS_ENABLED=true --env HUBONE_MDNS_ENABLED=true \
  --env HUBONE_HOSTNAME=hubone.local \
  --env HUBONE_PUBLIC_URL=https://hubone.local \
  --env HUBONE_ADMIN_PASSWORD="$(openssl rand -hex 32)" \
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
