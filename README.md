# HubOne

An open, local-first dashboard for projects and AI assistants.

HubOne is currently a prototype. The first demo displays sample project data from a local Rust service and a React dashboard. Assistant connectors, administration, kiosk startup, and automatic release updates are planned next.

## Project layout

- `frontend/` contains the React and Vite dashboard.
- `backend/` contains the Rust HTTP service and API.
- `deploy/systemd/` contains service templates for Linux deployment.
- `scripts/` contains packaging helpers.
- `.github/workflows/` contains CI and release workflows.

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

Open `http://127.0.0.1:8080`. The demo API binds to localhost by default. Set `HUBONE_BIND=0.0.0.0:8080` to make the demo reachable from another device on the same network.

## License

HubOne is distributed under the PolyForm Noncommercial License 1.0.0. See [`LICENSE`](LICENSE).
