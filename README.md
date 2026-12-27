# HubOne

An open, local-first dashboard for projects and AI assistants.

HubOne is currently a prototype. It has a Morwintar-themed full-screen kiosk at `/kiosk` and a separate administration view at `/` for connections and WakeWorlds. Those management APIs are still being built; the current data is demonstrative.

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

Open `http://127.0.0.1:8080` for administration or `http://127.0.0.1:8080/kiosk` for the display. Stop the service with Ctrl+C.

To install it as a system service that starts with Linux:

```sh
sudo ./install.sh
```

The installer requires Ubuntu or another Linux distribution using systemd on x86_64. It installs HubOne under `/opt/hubone` and enables `hubone.service`.

After installation, run `hubone update` to check GitHub and install the newest published release. The installer also enables a systemd timer that performs this check once a day. Updates are downloaded over HTTPS, checked against the release SHA-256 file, and only then installed. The kiosk and dashboard services restart as part of applying a release.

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

Open `http://127.0.0.1:8080` for administration or `http://127.0.0.1:8080/kiosk` for the kiosk. The systemd service listens on port 8080 on the local network.

## License

HubOne is distributed under the PolyForm Noncommercial License 1.0.0. See [`LICENSE`](LICENSE).
