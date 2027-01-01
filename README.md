# HubOne

An open, local-first dashboard for projects and AI assistants.

HubOne is currently a prototype. It has a Morwintar-themed full-screen kiosk at `/` and a separate administration view at `/admin` for connections and WakeWorlds. `/kiosk` remains available as a compatibility route. Those management APIs are still being built; the current data is demonstrative.

## Project layout

- `frontend/` contains the React and Vite dashboard.
- `backend/` contains the Rust HTTP service and API.
- `deploy/systemd/` contains the systemd service template.
- `deploy/install.sh` installs a packaged release as a systemd service.
- `.github/workflows/` contains CI and release workflows.

## GitHub build flow

Pull requests targeting `main` or `dev` run the `CI` workflow. In GitHub, create rules for both branches that require a pull request and require the `Frontend checks` and `Backend checks` status checks to pass. This is the setting that blocks merges while CI is red; the workflow alone cannot block a merge. Disable force pushes if rebases must also go through a reviewed PR.

After a successful CI run caused by a push to `main` or `dev`, `release.yml` builds the Linux binary and `docker.yml` builds the multi-platform Docker image. A push to `main` creates the next test release and publishes the `main` image tag. A push to `dev` uploads a 30-day binary artifact and publishes the `dev` image tag. Both workflows run after the same CI succeeds; neither builds on a PR or another branch.

Images are published to `ghcr.io/mrlutin/hubone` for `linux/amd64` and `linux/arm64`. Each build also gets a version and commit tag. The first GHCR package may need its visibility changed to **Public** in the package settings before users can pull it anonymously.

## Docker installation

The Docker deployment currently packages the HubOne server and web UI. ScribeCrate, Piper and databases will be added as their service contracts are integrated.

On a Linux host with Docker Engine and the Compose plugin:

```sh
cp .env.example .env
./deploy/install-docker.sh
```

The installer generates a 256-bit admin password on first run, saves it in the mode-600 `.env` file and prints it once. It then pulls the latest `main` image and starts the service. To use development builds, set `HUBONE_VERSION=dev` in `.env`. Run the installer again to pull and apply the latest image for that channel. HubOne data and its local certificate authority stay in the `hubone_data` Docker volume.

The image runs as UID 10001. Its `setpriv` launcher acquires only `NET_BIND_SERVICE`, passes that capability to HubOne and enables `no_new_privs` before executing the server. Compose drops every other capability and keeps the root filesystem read-only. Do not set `no-new-privileges` before the launcher runs: Linux would suppress the file capability required for port 443. The Docker workflow verifies the actual server UID, capability sets, `no_new_privs` and HTTPS on port 443 before publishing.

The container uses the host network so the HubOne server can announce `hubone.local` with mDNS. HTTPS serves the kiosk at `/` and administration at `/admin` on port 443. HTTP is bound only to `127.0.0.1:18080` for local health checks. The first browser visit uses HubOne’s local certificate authority; devices must install and trust that CA before browsers treat HTTPS as trusted. The kiosk setup screen links to the public CA certificate.

## Native HTTPS and mDNS

The Linux binary and systemd installer remain available in every main release. The installer creates `/etc/hubone/hubone.env` with a random admin password if one is not present. To enable the same HTTPS and mDNS mode natively, add these values to that file:

```ini
HUBONE_BIND=0.0.0.0:443
HUBONE_TLS_ENABLED=true
HUBONE_MDNS_ENABLED=true
HUBONE_HOSTNAME=hubone.local
HUBONE_PUBLIC_URL=https://hubone.local
```

Then restart `hubone.service`. The existing local kiosk URL remains available over loopback HTTP on `127.0.0.1:8080`; other devices use `https://hubone.local`.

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

The daily systemd check follows the installed release channel: test builds update from test builds, and stable builds update from stable releases. New packages are downloaded over HTTPS and checked against their SHA-256 checksum before installation. The installer checks the API and kiosk page and restores the previous release if startup fails. The first upgrade from a build without live refresh restarts the display once.

The OIDC issuer is selected when GitHub Actions builds the release. Pre-release tags (for example `v0.0.0-test.11`) use the MrLutin Media preview at `https://id.backend-feature-account-port-uwtdgv.laravel.cloud`; stable tags (for example `v1.0.0`) use `https://id.mrlutin.dev`. Check the embedded issuer at `http://127.0.0.1:8080/api/health` in the `identity_issuer` field. A local build defaults to the preview issuer; set `HUBONE_OIDC_ISSUER` at compile time to override it.

The admin connection screen requires a local password. Generate and configure one on Ubuntu after installing HubOne:

```sh
sudo install -d -o root -g hubone -m 0750 /etc/hubone
printf 'HUBONE_ADMIN_PASSWORD=%s\n' "$(openssl rand -hex 32)" | sudo tee /etc/hubone/hubone.env >/dev/null
sudo chown root:hubone /etc/hubone/hubone.env
sudo chmod 0640 /etc/hubone/hubone.env
sudo systemctl restart hubone.service
```

Once the public OAuth client is registered, add its `client_id` to the same file as `HUBONE_MRLUTIN_CLIENT_ID=...` and restart the service. The `client_id` is public; no client secret is stored in HubOne. The admin password protects connection, polling status, QR display and disconnect operations. OAuth tokens stay in `/var/lib/hubone` with owner-only file permissions.

Run `hubone reload` on the server to reload each open kiosk and admin page at its current URL. This is a full browser refresh, so save edits first. The browser process stays open. After upgrading from an older release, refresh any tab that still has the previous code once by hand.

Both pages listen to the read-only stream at `/api/kiosk/events`. A change to the server version or refresh counter triggers one page reload. Visible pages also check `/api/health` every ten seconds and when they resume, so they can recover from a missed event. The first event establishes the baseline and does not cause a reload loop.

The kiosk is responsive and includes a web app manifest and icons for browser installation. On iPad, open HubOne in Safari and use Share → Add to Home Screen. On desktop, browsers that support app installation can offer an install action when the site is served from a secure origin. The current LAN address uses HTTP, so desktop app installation may require HTTPS. The app needs the HubOne server on the local network and does not cache an offline copy.

When the kiosk is opened locally at `http://127.0.0.1:8080/`, it can show a small, low-resolution camera preview. Chromium must be allowed to use the camera the first time. The preview stays inside that local browser tab: HubOne does not record it or send it to other devices. Opening HubOne from a LAN address does not request that device's camera. This preview does not perform face recognition.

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

## Kiosk microphone (development)

An approved kiosk can record a question with its own microphone and play Morwintar’s reply on that same device. The server handles ScribeCrate transcription, a local OpenAI-compatible chat endpoint such as LM Studio, then Piper synthesis. It returns the transcript, answer and WAV audio to the requesting browser; it does not play the response on the server’s speakers. Audio and conversation text are not saved by HubOne. Upstream services may have their own local logging policies.

1. Open the kiosk over trusted HTTPS and choose **Relier ce kiosque**. Give it a name. No microphone is requested during enrollment.
2. In **Admin → Connexions → Kiosques et microphones**, sign in with the local admin password, compare the code with the requesting device and approve it. Pending requests expire after 15 minutes.
3. On the kiosk, select **Parler à Morwintar**, allow the browser microphone, then choose **Arrêter et envoyer**. Recording stops automatically after 30 seconds and releases the microphone before upload.
4. The answer plays on that kiosk. If the browser blocks automatic playback, use the audio player displayed below the answer. Cancelling or leaving the page releases the microphone.

Every browser profile has its own revocable token. Approvals survive server restarts in the mode-600 `kiosks.json` file in `HUBONE_DATA_DIR`. Revocation blocks subsequent voice requests, including after a page refresh. A request already being processed is not cancelled remotely. Enrollment is bounded to 16 pending requests and 64 approved devices. Audio uploads are limited to 2 MiB, response WAV files to 6 MiB and the server processes one conversation at a time. Browser recording supports WebM/Opus, MP4 (Safari) or Ogg, depending on the available recorder. Physical iPad/Safari validation is still required.

Set the following in the Compose `.env` file (or the native service environment), then recreate/restart the server:

```dotenv
HUBONE_VOICE_ENABLED=true
HUBONE_VOICE_STT_URL=http://127.0.0.1:9000/v1/audio/transcriptions
HUBONE_VOICE_STT_API_KEY=your-local-stt-key
HUBONE_VOICE_LLM_URL=http://192.168.1.20:1234/v1/chat/completions
HUBONE_VOICE_LLM_MODEL=your-loaded-model-id
HUBONE_VOICE_LLM_API_KEY=
HUBONE_VOICE_TTS_URL=http://127.0.0.1:5000/synthesize
```

The URLs are full endpoints, not API base URLs. STT and model API keys remain on the server and are never sent to kiosks. This implementation accepts local network service addresses, disables proxy environment variables and does not follow service redirects. Cloud providers require a separate, explicitly consented integration.

With HubOne using `network_mode: host`, STT and Piper must be reachable from the host: publish their ports only on loopback (for example `127.0.0.1:9000:9000` and `127.0.0.1:5000:5000`), or configure another reachable private address. Docker bridge service names are not resolved from a host-network container. Enabling this feature does not install those services.

Validation:

```sh
cargo build --manifest-path backend/Cargo.toml
python3 deploy/test_kiosk_voice.py backend/target/debug/hubone
cd frontend
npm run build
npm run test:voice
```

The browser test uses synthetic input and local stub services. It validates approval, capture lifecycle, upload, response playback, permission refusal and revocation without recording a real microphone.

### Diagnostic du compte MrLutin Media

Dans **Admin → Connexions**, le compte connecté affiche les champs retournés par `UserInfo` : nom, identifiant, courriel, vérification du courriel et identifiant du compte, lorsqu’ils sont présents. Le panneau **Diagnostic de l’issuer** expose le document de découverte OIDC complet, les clés publiques JWKS et tous les claims UserInfo accessibles avec l’autorisation actuelle. Le bouton d’actualisation relit ces informations sans relancer le Device Flow.

L’endpoint `GET /api/integrations/mrlutin-media/diagnostics` nécessite une session admin locale et répond avec `Cache-Control: no-store`. Les jetons, secrets et mots de passe sont masqués récursivement. Les appels UserInfo et JWKS restent sur l’origine HTTPS de l’issuer, sans suivre les redirections. Une erreur de lecture du profil reste visible indépendamment de la connexion OAuth. Les scopes demandés sont `openid profile email`, avec `role` lorsque l’issuer l’annonce. Une connexion existante doit être réautorisée pour obtenir ce scope supplémentaire; les scopes annoncés par l’issuer ne garantissent pas leur attribution. Ce diagnostic n’explore pas les API métier ni les endpoints d’écriture.

### Persisting local HTTPS identity

HubOne keeps its local CA, server certificate and private keys in `HUBONE_DATA_DIR/pki` (`/var/lib/hubone/pki` in the persistent Compose volume). Deployments and restarts reuse the existing server certificate and key. The server renews its leaf certificate under the same CA when fewer than 30 days remain or the hostname changes. Incomplete, mismatched or corrupted identities cause a startup error rather than silently replacing trusted credentials. Keep the data volume when updating; do not run `docker compose down -v` unless intentionally deleting the installation.


## Codex subscription gateway (development)

The Rust server exposes an authenticated, OpenAI-compatible subset at `https://hubone.local/api/v1`. Codex CLI **0.180.0** and its matching official `codex-code-mode-host` helper are included in the Docker image for amd64 and arm64, downloaded from the official release with pinned SHA-256 checksums. Native installations keep using the HubOne binary and must install Codex separately, or set `HUBONE_CODEX_BIN` to its executable. `HUBONE_CODEX_ENABLED=false` disables the integration.

### Connect a personal ChatGPT subscription

1. Open **Admin → Connexions IA → Codex · abonnement ChatGPT** and sign in with the local admin password.
2. Read and accept the notice that requests go to OpenAI and use the subscription's limits. Select **Obtenir un Device Code**, open the official authorization link, and enter the displayed code. Device-code login may need to be enabled in the ChatGPT account's security settings.
3. The admin checks connection status automatically. Codex manages OAuth renewal; HubOne never returns the GPT access/refresh tokens to browsers or API callers.
4. Generate a dedicated HubOne API key. Copy it when displayed; it is not shown again. Replacing it immediately revokes the previous key for subsequent requests. The local admin password cannot authenticate `/api/v1` requests.

Codex runs as an unprivileged child process over private stdio, not an exposed RPC port. Its isolated home lives under `HUBONE_DATA_DIR/codex/home`; the API key is stored separately with mode 600. Keep the persistent data volume between deployments. This integration does not copy or reuse another Linux user's Codex credentials. Each installation connects its own authorized account; the gateway is for personal, locally hosted use rather than sharing one subscription as a public service.

### Connect Open WebUI on another machine

- Chat connection base URL: `https://hubone.local/api/v1`; key: the dedicated HubOne key. Choose a chat model returned by `/models`.
- This first version accepts **text conversations**. Disable model tools/function calling and use **Legacy** function-calling mode in Open WebUI when using its image toggle. Native tool-call delegation, RAG tool execution and arbitrary function calls are not implemented by this gateway.
- In Open WebUI, set **Function Calling → Legacy** for the HubOne chat model (Workspace → Models → Edit → Advanced Parameters). Leave sampling/output controls such as temperature and max tokens at **Default**. Avoid changing the global defaults for your other providers.
- Under **Admin → Settings → Images & Videos**, enable Image Generation and add a generating connection. Use **Image** in the chat input’s + menu to request an image; keep the normal chat model selected. Image editing is not supported.
- Image connection: OpenAI-compatible, same URL and key, model **`codex-image`**, response format `b64_json`, size `auto`, `1024x1024`, `1536x1024` or `1024x1536`. `codex-image` is a HubOne alias that asks Codex's built-in image tool; it is not a separate entitlement or upstream chat model.
- The TrueNAS Open WebUI container must resolve `hubone.local` to the iMac and trust HubOne's existing local CA. If mDNS is unavailable inside that container, add a host/DNS entry for `hubone.local` pointing to the server's LAN IP. Install the CA in the container's trust store; keep TLS verification enabled.

| Endpoint | Supported behavior |
| --- | --- |
| `GET /api/v1/models` | Codex's account catalog plus the `codex-image` alias; a catalog listing does not guarantee entitlement |
| `POST /api/v1/chat/completions` | Text `system`, `developer`, `user` and `assistant` history; JSON response or SSE with `stream: true` |
| `POST /api/v1/images/generations` | One image per request (`n: 1`), returned as `data[].b64_json` |

Unsupported active chat sampling/output parameters and tools are rejected with an actionable message naming the setting to reset. Empty tool/function lists, `tool_choice: "none"`, `function_call: "none"`, `response_format: {"type":"text"}`, empty stop lists and `logprobs: false` are accepted as disabled features. Image size and quality are passed as composition hints to the built-in tool; exact pixel dimensions are not guaranteed. Image editing and URL-based image responses are not yet supported. Images returned through Open WebUI are retained according to Open WebUI's own storage settings.

Only one generation runs at a time; concurrent attempts receive HTTP 429. Requests have bounded bodies and generation deadlines (180 seconds for chat, 300 for images). Each API call uses a new ephemeral Codex thread, with its text history supplied by the caller. Repository instruction discovery is disabled (`project_doc_max_bytes=0`): this API does not load host AGENTS.md files or need nested Linux namespaces for that discovery. Docker seccomp, capabilities and no-new-privileges remain unchanged. Temporary workspace images are deleted after the request. Streaming forwards only public assistant text, not reasoning or raw tool events. The official Code Mode helper provides isolated JavaScript orchestration for catalog models and the built-in image tool; it does not expose Open WebUI function calls or a system terminal. Shell, command execution, patching, apps, plugins, browser and multi-agent tools are disabled; any interactive approval request fails closed. Named permission profiles deny filesystem access outside the per-request workspace and Codex’s minimal runtime paths. Chat workspaces are read-only; image workspaces are writable. API clients cannot supply filesystem paths or Codex configuration. A non-streaming request already in progress may finish after its client disconnects; the generation permit remains held until it ends.

OpenAI processes the submitted messages and images using the account's subscription allowances and policies. No API-key billing fallback is configured. Included access and limits depend on the connected account; image generation can consume the allowance faster than ordinary text. Disconnecting GPT blocks subsequent generations; key replacement does not cancel a request already in progress.

Admin endpoints (local admin session required): `GET /api/admin/codex`, `POST /api/admin/codex/device` with `{"consent":true}`, `POST /api/admin/codex/disconnect`, and `POST /api/admin/codex/api-key`.

Validation: `python3 deploy/test_codex_gateway.py backend/target/debug/hubone` uses a local fake RPC server to exercise authorization, consent, SSE, image retrieval/path isolation, concurrency, key rotation and restart persistence. `npm run test:codex` exercises the admin UI in Chromium. The Docker smoke test initializes the packaged real Codex app-server with a fresh account, verifies non-root HTTPS and checks unchanged TLS files across restart. A real subscription login and a live text/image request must be validated after the user completes Device Code authorization.
