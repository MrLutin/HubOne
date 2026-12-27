# HubOne

An open, local-first dashboard for projects and AI assistants.

HubOne is currently a prototype. It has a Morwintar-themed full-screen kiosk at `/` and a separate administration view at `/admin` for connections and WakeWorlds. `/kiosk` remains available as a compatibility route. Those management APIs are still being built; the current data is demonstrative.

## Project layout

- `frontend/` contains the React and Vite dashboard.
- `backend/` contains the Rust HTTP service and API.
- `deploy/systemd/` contains the systemd service template.
- `deploy/install.sh` installs a packaged release as a systemd service.
- `.github/workflows/` contains CI and release workflows.

## Try the Linux test release

Download `hubone-linux-x86_64.tar.gz` from the [latest release](https://github.com/MrLutin/HubOne/releases), then extract and enter the package:

```sh
tar -xzf hubone-linux-x86_64.tar.gz
cd hubone
```

To run it without installing:

```sh
./hubone
```

Open `http://127.0.0.1:8080/` for the kiosk or `http://127.0.0.1:8080/admin` for administration. Stop the service with Ctrl+C.

To install it as a system service that starts with Linux:

```sh
sudo ./install.sh
```

The installer targets Ubuntu 24.04 on x86_64 with systemd, Python 3.12, curl, sudo, tar and flock. It enables `hubone.service` and links `/usr/local/bin/hubone` directly to `/opt/hubone/hubone`.

The binary, updater, frontend and `VERSION` file stay in `/opt/hubone` across upgrades. Application data stays in `/var/lib/hubone`. When migrating from the versioned layout, the installer saves a verified copy of `current` and `releases` in `/var/backups/hubone/legacy.tar.gz` before retiring those paths. Later updates use temporary staging space only.

Run these commands from any directory, including over SSH.

```sh
hubone update     # Check GitHub and install a newer Linux release
hubone reload     # Reload all connected kiosk and admin pages like F5
hubone restart    # Restart the display if the browser is frozen
hubone --version  # Show the installed version and short Git commit
```

`hubone --version`, `hubone version` and `hubone -V` work offline without sudo. A test release prints a line such as `HubOne v0.0.0 · Test 8 · Build (13ed5be)`. The seven-character commit links to GitHub in compatible terminals. Scripts can use `hubone --version --raw` to read only `0.0.0-test.8`. GitHub Actions embeds the full commit at compile time. Local builds without `HUBONE_COMMIT` show `Build local`.

`update`, `reload` and `restart` use sudo. If an existing `hubone-kiosk.service` points to `/kiosk`, the installer changes it to `/` and restarts the local display once. The package does not install a browser.

The daily systemd check includes published test builds. New packages are downloaded over HTTPS and checked against their SHA-256 checksum before installation. The installer checks the API and kiosk page and restores the previous release if startup fails. The first upgrade from a build without live refresh restarts the display once.

Run `hubone reload` on the server to reload each open kiosk and admin page at its current URL. This is a full browser refresh, so save edits first. The browser process stays open. After upgrading from an older release, refresh any tab that still has the previous code once by hand.

Both pages listen to the read-only stream at `/api/kiosk/events`. A change to the server version or refresh counter triggers one page reload. Visible pages also check `/api/health` every ten seconds and when they resume, so they can recover from a missed event. The first event establishes the baseline and does not cause a reload loop.

The kiosk is responsive and includes a web app manifest and icons for browser installation. On iPad, open HubOne in Safari and use Share → Add to Home Screen. On desktop, browsers that support app installation can offer an install action when the site is served from a secure origin. The current LAN address uses HTTP, so desktop app installation may require HTTPS. The app needs the HubOne server on the local network and does not cache an offline copy.

`/kiosk?motion=off` remains available for a still display. The dashboard includes local copies of Cinzel, Manrope and DM Mono with their font licenses.

Inspect the schedule with `systemctl list-timers hubone-update.timer`. To switch to manual updates, run `sudo systemctl disable --now hubone-update.timer`.

## Development

Requirements are Node.js 22 or newer and Rust stable.

```sh
cd frontend
npm ci
npm run dev
```

In another terminal:

```sh
cargo run --manifest-path backend/Cargo.toml
```

The Vite development server proxies `/api` requests to the Rust service at `http://127.0.0.1:8080`.

To build and run the production-style demo:

```sh
npm --prefix frontend ci
npm --prefix frontend run build
cargo run --manifest-path backend/Cargo.toml
```

Open `http://127.0.0.1:8080/` for the kiosk or `http://127.0.0.1:8080/admin` for administration. The systemd service listens on port 8080 on the local network.

## License

HubOne is distributed under the PolyForm Noncommercial License 1.0.0. See [`LICENSE`](LICENSE).
