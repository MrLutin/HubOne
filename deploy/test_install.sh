#!/usr/bin/env bash
# Exercise the packaged installer in a disposable tree with no root or systemd.
set -euo pipefail
cd "$(dirname "$0")"
root="$(mktemp -d)"
trap 'rm -rf -- "$root"' EXIT
export root
base="$root/opt/hubone"
units="$root/etc/systemd/system"
cli="$root/usr/local/bin/hubone"
backup="$root/var/backups/hubone/legacy.tar.gz"
mkdir -p "$root"/{run,bin,package/frontend/dist,usr/local/bin,var/lib/hubone} "$units"
echo configured > "$root/var/lib/hubone/setup-complete"
cp systemd/hubone* hubone-update "$root/package/"
echo '<html>HubOne</html>' > "$root/package/frontend/dist/index.html"
sed -e "s|/opt/hubone|$base|g; s|/etc/systemd/system|$units|g" \
    -e "s|/usr/local/bin|$root/usr/local/bin|g; s|/run/hubone|$root/run/hubone|g" \
    -e "s|/var/|$root/var/|g; s|/usr/bin/python3|$(command -v python3)|g" \
    -e '/^\[\[ \$EUID/d; /^if ! getent group/,/^fi$/d; /^if ! id hubone/,/^fi$/d' \
    -e 's/-o root -g root //g; s/-o hubone -g hubone //g; s/{1\.\.20}/1/' \
    install.sh > "$root/package/install.sh"
cat > "$root/package/hubone" <<'EOF'
#!/bin/bash
[[ "$*" == "--version --raw" ]] || exit 2
cat "$(dirname "$(readlink -f "$0")")/VERSION"
EOF
cat > "$root/bin/curl" <<'EOF'
#!/bin/bash
[[ ! -e "$root/offline" ]] || exit 1
echo "{\"status\":\"ok\",\"version\":\"$(cat "$root/opt/hubone/VERSION")\"}"
EOF
cat > "$root/bin/systemctl" <<'EOF'
#!/bin/bash
echo "$*" >> "$root/systemctl.log"
EOF
chmod +x "$root/bin/"*
export PATH="$root/bin:$PATH"
install_build() {
  echo "$1" > "$root/package/VERSION"
  bash "$root/package/install.sh"
}
expect_rollback() {
  touch "$root/offline"
  if install_build 0.0.0-test.8; then
    echo "Broken build installed" >&2
    exit 1
  fi
  unlink "$root/offline"
}

old="$base/releases/0.0.0-test.6"
mkdir -p "$old"
echo 0.0.0-test.6 > "$old/VERSION"
install -m 0755 "$root/package/hubone" "$old/hubone"
ln -s "$old" "$base/current"
ln -s "$base/current/hubone" "$cli"
echo original > "$units/hubone.service"
expect_rollback
[[ "$("$cli" --version --raw)" == "0.0.0-test.6" && ! -e "$backup" ]]
grep -qx original "$units/hubone.service"

install_build 0.0.0-test.7
grep -qx 'try-restart hubone-kiosk.service' "$root/systemctl.log"
[[ "$(readlink -f "$cli")" == "$base/hubone" && ! -L "$base/current" && ! -e "$base/releases" ]]
tar -xOzf "$backup" releases/0.0.0-test.6/VERSION | grep -qx 0.0.0-test.6
expect_rollback
[[ "$("$cli" --version --raw)" == "0.0.0-test.7" ]]
install_build 0.0.0-test.8
[[ "$(grep -cx 'try-restart hubone-kiosk.service' "$root/systemctl.log")" -eq 1 ]]
[[ "$("$cli" --version --raw)" == "0.0.0-test.8" ]]
[[ -x "$base/hubone-update" && -f "$base/frontend/dist/index.html" ]]
[[ "$(find "$base" -mindepth 1 -maxdepth 1 | wc -l)" -eq 4 ]]
grep -qx configured "$root/var/lib/hubone/setup-complete"

# A first installation must not introduce any version-specific paths either.
mv "$base" "$root/migrated"
mv "$units" "$root/old-units"
mkdir -p "$units"
unlink "$cli"
install_build 0.0.0-test.9
[[ "$("$cli" --version --raw)" == "0.0.0-test.9" && ! -e "$base/releases" ]]
