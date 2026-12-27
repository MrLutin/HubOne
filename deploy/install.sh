#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"

if [[ ! -x "$SCRIPT_DIR/hubone" || ! -d "$SCRIPT_DIR/frontend/dist" || ! -f "$SCRIPT_DIR/hubone.service" || ! -f "$SCRIPT_DIR/hubone-update" || ! -f "$SCRIPT_DIR/hubone-update.service" || ! -f "$SCRIPT_DIR/hubone-update.timer" || ! -f "$SCRIPT_DIR/hubone-wrapper" || ! -f "$SCRIPT_DIR/VERSION" ]]; then
  echo "Package incomplet : lancez install.sh depuis le dossier extrait de HubOne." >&2
  exit 1
fi

VERSION="$(<"$SCRIPT_DIR/VERSION")"
if [[ ! "$VERSION" =~ ^[0-9A-Za-z._+-]+$ ]]; then
  echo "Version du paquet invalide." >&2
  exit 1
fi

if [[ "$(uname -m)" != "x86_64" ]]; then
  echo "Ce paquet prend en charge Linux x86_64 seulement." >&2
  exit 1
fi

if [[ "$(id -u)" -ne 0 ]]; then
  echo "Relancez l'installation avec : sudo ./install.sh" >&2
  exit 1
fi

if ! command -v systemctl >/dev/null 2>&1; then
  echo "systemd est requis pour installer le service HubOne." >&2
  exit 1
fi

if ! getent group hubone >/dev/null; then
  groupadd --system hubone
fi
if ! id hubone >/dev/null 2>&1; then
  useradd --system --gid hubone --home-dir /var/lib/hubone --no-create-home --shell /usr/sbin/nologin hubone
fi

release_dir="/opt/hubone/releases/$VERSION"
install -d -o root -g root -m 0755 "$release_dir"
cp -a "$SCRIPT_DIR"/. "$release_dir"/
chown -R root:root "$release_dir"
chmod 0755 "$release_dir/hubone" "$release_dir/install.sh"
install -d -o root -g root -m 0755 /opt/hubone
ln -sfn "$release_dir" /opt/hubone/current

install -d -o hubone -g hubone -m 0750 /var/lib/hubone
install -m 0644 "$release_dir/hubone.service" /etc/systemd/system/hubone.service
install -m 0644 "$release_dir/hubone-update.service" /etc/systemd/system/hubone-update.service
install -m 0644 "$release_dir/hubone-update.timer" /etc/systemd/system/hubone-update.timer
install -d -o root -g root -m 0755 /opt/hubone/bin
install -m 0755 "$release_dir/hubone-update" /opt/hubone/bin/hubone-update
install -m 0755 "$release_dir/hubone-wrapper" /usr/local/bin/hubone
systemctl daemon-reload
systemctl enable --now hubone.service
systemctl restart hubone.service
systemctl enable --now hubone-update.timer

echo "HubOne $VERSION est installé et démarré."
echo "Mise à jour manuelle : hubone update"
echo "Vérification automatique : chaque jour via hubone-update.timer"
echo "Ouvrez http://127.0.0.1:8080 sur cet iMac."
echo "État du service : sudo systemctl status hubone"
