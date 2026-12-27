#!/usr/bin/env bash
set -euo pipefail
umask 022
cd -- "$(dirname -- "${BASH_SOURCE[0]}")"

fail() { echo "$*" >&2; exit 1; }
[[ $EUID -eq 0 ]] || fail "Lancez sudo ./install.sh."
[[ $(uname -m) == x86_64 ]] || fail "Linux x86_64 requis."
for file in hubone frontend/dist/index.html hubone.service hubone-update hubone-update.service hubone-update.timer VERSION; do
  [[ -f "$file" ]] || fail "Fichier manquant dans le paquet HubOne ($file)."
done
version="$(<VERSION)"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-test\.[0-9]+)?$ ]] || fail "Version du paquet invalide."
for tool in systemctl curl flock sudo; do
  command -v "$tool" >/dev/null || fail "Installez $tool avant de continuer."
done
/usr/bin/python3 -I -c 'import hashlib, tarfile; assert hasattr(hashlib,"file_digest") and hasattr(tarfile,"data_filter")' ||
  fail "Python 3.12 ou une version compatible est requis."

exec 9>/run/hubone-install.lock
flock -n 9 || fail "Une installation est déjà en cours."
if ! getent group hubone >/dev/null; then
  groupadd --system hubone
fi
if ! id hubone >/dev/null 2>&1; then
  useradd --system --gid hubone --home-dir /var/lib/hubone --no-create-home --shell /usr/sbin/nologin hubone
fi

base=/opt/hubone
release="$base/releases/$version"
units=/etc/systemd/system
install -d -o root -g root -m 0755 "$base" "$base/releases" /usr/local/bin
install -d -o hubone -g hubone -m 0750 /var/lib/hubone
previous="$(readlink -f "$base/current" || true)"
stage="$(mktemp -d "$base/.install.XXXXXX")"
trap 'rm -rf "$stage"' EXIT

if [[ -e "$release" ]]; then
  cmp -s hubone "$release/hubone" && cmp -s hubone-update "$release/hubone-update" ||
    fail "Un autre paquet existe déjà pour cette version."
else
  install -d -m 0755 "$stage/new/frontend/dist"
  install -m 0755 hubone hubone-update install.sh "$stage/new/"
  install -m 0644 VERSION hubone.service hubone-update.service hubone-update.timer "$stage/new/"
  cp -R frontend/dist/. "$stage/new/frontend/dist/"
  chmod -R u=rwX,go=rX "$stage/new/frontend"
  mv -T "$stage/new" "$release"
fi
[[ "$("$release/hubone" --version)" == "HubOne $version" ]] || fail "Version du binaire incorrecte."

activate() {
  ln -s "$1" "$stage/link" && mv -Tf "$stage/link" "$base/current"
}
healthy() {
  local attempt
  for attempt in {1..20}; do
    if curl -qfs --noproxy '*' --max-time 2 http://127.0.0.1:8080/api/health |
      /usr/bin/python3 -I -c 'import json,sys; d=json.load(sys.stdin); sys.exit(d.get("version")!=sys.argv[1] or d.get("status")!="ok")' "$version" 2>/dev/null &&
      curl -qfs --noproxy '*' --max-time 2 http://127.0.0.1:8080/kiosk -o /dev/null; then
      return 0
    fi
    sleep 1
  done
  return 1
}

if [[ -f "$units/hubone.service" ]]; then
  cp "$units/hubone.service" "$stage/previous.service"
fi
install -m 0644 "$release/hubone.service" "$units/hubone.service"
systemctl daemon-reload
systemctl enable --quiet hubone.service
activate "$release"
if ! systemctl restart hubone.service || ! healthy; then
  if [[ -f "$stage/previous.service" && -x "$previous/hubone" && "$previous" != "$release" ]]; then
    activate "$previous"
    install -m 0644 "$stage/previous.service" "$units/hubone.service"
    systemctl daemon-reload
    systemctl restart hubone.service
    fail "Échec du démarrage. Version précédente réactivée."
  fi
  fail "HubOne ne répond pas. Consultez journalctl -u hubone."
fi

ln -sfnT "$base/current/hubone" /usr/local/bin/hubone
first_timer=0
[[ -f "$units/hubone-update.timer" ]] || first_timer=1
install -m 0644 "$release/hubone-update.service" "$release/hubone-update.timer" "$units/"
systemctl daemon-reload
if (( first_timer )); then
  systemctl enable --quiet --now hubone-update.timer
elif systemctl is-active --quiet hubone-update.timer; then
  systemctl restart hubone-update.timer
fi
if systemctl is-active --quiet hubone-kiosk.service; then
  systemctl try-restart hubone-kiosk.service || fail "HubOne est installé. Relancez le kiosque avec hubone reload."
fi
echo "HubOne $version installé."
