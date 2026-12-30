#!/usr/bin/env bash
set -euo pipefail
umask 077
repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd -- "$repo_root"

command -v docker >/dev/null || { echo "Docker Engine est requis." >&2; exit 1; }
docker compose version >/dev/null || { echo "Le greffon Docker Compose est requis." >&2; exit 1; }

if [[ ! -f .env ]]; then
  cp .env.example .env
fi
chmod 0600 .env

generated_password="$(python3 - .env <<'PY'
from pathlib import Path
import secrets
import sys

path = Path(sys.argv[1])
lines = path.read_text(encoding="utf-8").splitlines()
password_index = next((i for i, line in enumerate(lines) if line.startswith("HUBONE_ADMIN_PASSWORD=")), None)
if password_index is not None and lines[password_index].partition("=")[2].strip():
    print("")
else:
    password = secrets.token_hex(32)
    setting = f"HUBONE_ADMIN_PASSWORD={password}"
    if password_index is None:
        lines.append(setting)
    else:
        lines[password_index] = setting
    path.write_text("\n".join(lines).rstrip() + "\n", encoding="utf-8")
    print(password)
PY
)"

docker compose pull
docker compose up -d
if [[ -n "$generated_password" ]]; then
  printf 'Mot de passe admin HubOne généré : %s\n' "$generated_password"
  echo "Il est aussi conservé dans $repo_root/.env."
fi
echo "HubOne est disponible sur https://hubone.local (si le réseau prend en charge mDNS)."
echo "Mise à jour ultérieure : exécuter à nouveau deploy/install-docker.sh."
