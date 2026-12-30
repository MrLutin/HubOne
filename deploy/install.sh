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
for tool in systemctl curl flock sudo tar; do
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
units=/etc/systemd/system
cli=/usr/local/bin/hubone
backup=/var/backups/hubone
kiosk_route_changed=0
kiosk_route_files=()
kiosk_route_backups=()
[[ ! -L "$base" ]] || fail "Le dossier HubOne ne doit pas être un lien symbolique."
if [[ ! -x "$base/hubone" || ! -f "$base/VERSION" ]]; then
  for item in hubone hubone-update VERSION frontend; do
    [[ ! -e "$base/$item" && ! -L "$base/$item" ]] || fail "Fichier existant à conserver ($base/$item)."
  done
fi
install -d -o root -g root -m 0755 "$base" /usr/local/bin
install -d -o hubone -g hubone -m 0750 /var/lib/hubone
install -d -o root -g hubone -m 0750 /etc/hubone
env_file=/etc/hubone/hubone.env
if [[ -L "$env_file" ]]; then
  fail "Le fichier de configuration ne doit pas être un lien symbolique ($env_file)."
fi
if [[ ! -e "$env_file" ]]; then
  install -o root -g hubone -m 0640 /dev/null "$env_file"
fi
if ! grep -Eq '^HUBONE_ADMIN_PASSWORD=.+$' "$env_file"; then
  admin_password="$(/usr/bin/python3 -I -c 'import secrets; print(secrets.token_hex(32))')"
  if grep -q '^HUBONE_ADMIN_PASSWORD=' "$env_file"; then
    sed -i "s/^HUBONE_ADMIN_PASSWORD=.*/HUBONE_ADMIN_PASSWORD=$admin_password/" "$env_file"
  else
    printf 'HUBONE_ADMIN_PASSWORD=%s\n' "$admin_password" >> "$env_file"
  fi
  chown root:hubone "$env_file"
  chmod 0640 "$env_file"
  echo "Mot de passe admin HubOne généré : $admin_password"
  echo "Conserve-le dans un endroit sûr; il est aussi dans $env_file."
fi
stage="$(mktemp -d "$base/.install.XXXXXX")"
trap 'rm -rf -- "$stage"' EXIT

# Keep the previous layout intact until the new service is healthy.
legacy=0
if [[ -L "$base/current" && -d "$base/releases" && ! -L "$base/releases" ]]; then
  previous="$(readlink -f "$base/current")"
  if [[ "${previous%/*}" == "$base/releases" && -f "$previous/VERSION" && -x "$previous/hubone" ]]; then
    legacy=1
    install -d -o root -g root -m 0700 "$backup"
    [[ ! -e "$backup/legacy.tar.gz" ]] || fail "Sauvegarde de migration déjà présente."
    (cd "$base" && tar -czf "$stage/legacy.tar.gz" current releases && tar -dzf "$stage/legacy.tar.gz")
  fi
fi

install -d -m 0755 "$stage/new/frontend/dist" "$stage/old"
install -m 0755 hubone hubone-update "$stage/new/"
install -m 0644 VERSION "$stage/new/"
cp -R frontend/dist/. "$stage/new/frontend/dist/"
chmod -R u=rwX,go=rX "$stage/new/frontend"
[[ "$("$stage/new/hubone" --version --raw)" == "$version" ]] || fail "Version du binaire incorrecte."

healthy() {
  local attempt
  for attempt in {1..20}; do
    if curl -qfs --noproxy '*' --max-time 2 http://127.0.0.1:8080/api/health |
      /usr/bin/python3 -I -c 'import json,sys; d=json.load(sys.stdin); sys.exit(d.get("version")!=sys.argv[1] or d.get("status")!="ok")' "$version" 2>/dev/null &&
      curl -qfs --noproxy '*' --max-time 2 http://127.0.0.1:8080/ -o /dev/null &&
      curl -qfs --noproxy '*' --max-time 2 http://127.0.0.1:8080/admin -o /dev/null &&
      curl -qfs --noproxy '*' --max-time 2 http://127.0.0.1:8080/kiosk -o /dev/null; then
      return 0
    fi
    sleep 1
  done
  return 1
}

migrate_kiosk_route() {
  local file index backup_path
  local -a candidates=()
  [[ -f "$units/hubone-kiosk.service" && ! -L "$units/hubone-kiosk.service" ]] &&
    candidates+=("$units/hubone-kiosk.service")
  shopt -s nullglob
  for file in "$units/hubone-kiosk.service.d"/*.conf; do
    [[ -f "$file" && ! -L "$file" ]] && candidates+=("$file")
  done
  shopt -u nullglob

  for file in "${candidates[@]}"; do
    grep -Fq 'http://127.0.0.1:8080/kiosk' "$file" || continue
    index=${#kiosk_route_files[@]}
    backup_path="$stage/old/kiosk-config/$index"
    install -d -m 0700 "${backup_path%/*}"
    cp -a -- "$file" "$backup_path"
    kiosk_route_files+=("$file")
    kiosk_route_backups+=("$backup_path")
    sed -i -- 's|http://127\.0\.0\.1:8080/kiosk|http://127.0.0.1:8080/|g' "$file"
    kiosk_route_changed=1
  done

  if (( kiosk_route_changed )); then
    systemctl daemon-reload
    if systemctl is-active --quiet hubone-kiosk.service; then
      systemctl try-restart hubone-kiosk.service || fail "HubOne est installé. Relancez le kiosque avec hubone restart."
    fi
  fi
}

first_timer=0
[[ -f "$units/hubone-update.timer" ]] || first_timer=1
managed=(hubone hubone-update VERSION frontend)
services=(hubone.service hubone-update.service hubone-update.timer)
for unit in "${services[@]}"; do
  if [[ -e "$units/$unit" ]]; then
    cp -a "$units/$unit" "$stage/old/"
  fi
done

# A failed install must not destroy the last working files.
rollback() {
  local status=$? item index
  trap - EXIT
  echo "Échec de l’installation. Restauration des fichiers précédents." >&2
  for item in "${managed[@]}"; do
    if [[ ! -e "$stage/new/$item" ]]; then
      mv -T "$base/$item" "$stage/new/$item"
    fi
    if [[ -e "$stage/old/$item" || -L "$stage/old/$item" ]]; then
      mv -T "$stage/old/$item" "$base/$item"
    fi
  done
  for item in "${services[@]}"; do
    if [[ -e "$stage/old/$item" || -L "$stage/old/$item" ]]; then
      cp -aT "$stage/old/$item" "$units/$item"
    else
      rm -f -- "$units/$item"
    fi
  done
  for index in "${!kiosk_route_files[@]}"; do
    cp -a -- "${kiosk_route_backups[$index]}" "${kiosk_route_files[$index]}"
  done
  systemctl daemon-reload
  if (( kiosk_route_changed )) && systemctl is-active --quiet hubone-kiosk.service; then
    systemctl try-restart hubone-kiosk.service || true
  fi
  if [[ -e "$stage/old/hubone.service" ]]; then
    systemctl restart hubone.service
  else
    systemctl stop hubone.service || true
  fi
  rm -rf -- "$stage"
  exit "$status"
}

trap rollback EXIT
for item in "${managed[@]}"; do
  if [[ -e "$base/$item" || -L "$base/$item" ]]; then
    mv -T "$base/$item" "$stage/old/$item"
  fi
  mv -T "$stage/new/$item" "$base/$item"
done
install -m 0644 "${services[@]}" "$units/"
systemctl daemon-reload
systemctl restart hubone.service
healthy || fail "HubOne ne répond pas. Consultez journalctl -u hubone."
systemctl enable --quiet hubone.service
migrate_kiosk_route
ln -sfnT "$base/hubone" "$cli"
trap 'rm -rf -- "$stage"' EXIT

if (( legacy )); then
  install -m 0600 "$stage/legacy.tar.gz" "$backup/legacy.tar.gz"
  cmp "$stage/legacy.tar.gz" "$backup/legacy.tar.gz"
  mv -T "$base/current" "$stage/legacy-link"
  mv -T "$base/releases" "$stage/legacy-releases"
fi
if (( first_timer )); then
  systemctl enable --quiet --now hubone-update.timer
elif systemctl is-active --quiet hubone-update.timer; then
  systemctl restart hubone-update.timer
fi
# Restart once for the old display route or a browser that predates live updates.
if ! (( kiosk_route_changed )) &&
   ! grep -qs '^ExecReload=/bin/kill -USR1 ' "$stage/old/hubone.service" &&
   systemctl is-active --quiet hubone-kiosk.service; then
  systemctl try-restart hubone-kiosk.service || fail "HubOne est installé. Relancez le kiosque avec hubone restart."
fi
echo "HubOne $version installé."
