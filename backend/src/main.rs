use axum::{
    extract::State,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        AppendHeaders, IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use axum_server::tls_rustls::RustlsConfig;
use qrcode::{render::svg, QrCode};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    convert::Infallible,
    env, fs,
    io::{self, IsTerminal, Read},
    net::{SocketAddr, UdpSocket},
    path::{Path, PathBuf},
    process::{self, Command},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{watch, Mutex};
use tokio_stream::{wrappers::WatchStream, StreamExt};
use tower_http::services::{ServeDir, ServeFile};

mod codex_gateway;
mod local_tls;
mod mdns;
mod mrlutin_media;
mod voice;

fn version() -> &'static str {
    option_env!("HUBONE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

fn oidc_issuer() -> String {
    env::var("HUBONE_OIDC_ISSUER")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| option_env!("HUBONE_OIDC_ISSUER").map(str::to_owned))
        .unwrap_or_else(|| "https://id.backend-feature-account-port-uwtdgv.laravel.cloud".into())
}

fn version_label(tag: &str, commit: Option<&str>, link: bool) -> String {
    let release = match tag.split_once("-test.") {
        Some((base, number)) => format!("v{base} · Test {number}"),
        None => format!("v{tag}"),
    };
    let sha = commit.unwrap_or_default();
    if !matches!(sha.len(), 40 | 64) || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return format!("HubOne {release} · Build local");
    }
    let short = &sha[..7];
    let hash = if link {
        let url = format!("https://github.com/MrLutin/HubOne/commit/{sha}");
        format!("\x1b]8;;{url}\x1b\\{short}\x1b]8;;\x1b\\")
    } else {
        short.to_owned()
    };
    format!("HubOne {release} · Build ({hash})")
}

const USAGE: &str = "hubone update     Installer la dernière version publiée
hubone reload     Actualiser les kiosques et les pages d’administration
hubone restart    Redémarrer le navigateur en cas de blocage
hubone --version  Afficher la version et le commit (alias : version, -V)";

#[derive(Serialize)]
struct Health {
    status: &'static str,
    app: &'static str,
    version: &'static str,
    identity_issuer: String,
    refresh: u64,
}

#[derive(Serialize)]
struct Dashboard {
    active_projects: u8,
    open_tasks: u8,
    focus_hours: f32,
    projects: Vec<Project>,
}

#[derive(Serialize)]
struct Project {
    name: &'static str,
    description: &'static str,
    progress: u8,
    status: &'static str,
    color: &'static str,
    next: &'static str,
}

#[derive(Serialize)]
struct SetupInfo {
    configured: bool,
    admin_url: String,
    root_ca_url: Option<String>,
}

#[derive(Clone)]
struct AppState {
    refresh: watch::Sender<u64>,
    mrlutin_media: mrlutin_media::MrlutinMedia,
    admin_auth: AdminAuth,
    voice: voice::Voice,
    gateway: codex_gateway::Gateway,
    root_ca_certificate_der: Option<PathBuf>,
}

#[derive(Clone)]
struct AdminAuth {
    password: Option<String>,
    inner: Arc<Mutex<AdminAuthState>>,
}

struct AdminAuthState {
    sessions: HashMap<String, Instant>,
    failed_logins: u8,
    blocked_until: Option<Instant>,
}

#[derive(Deserialize)]
struct AdminLoginRequest {
    password: String,
}

#[derive(Serialize)]
struct AdminLoginResponse {
    token: String,
    expires_in: u64,
}

#[derive(Serialize)]
struct AdminApiError {
    error: String,
}

const ADMIN_SESSION_TTL: Duration = Duration::from_secs(8 * 60 * 60);
const ADMIN_LOGIN_LOCKOUT: Duration = Duration::from_secs(60);

fn data_dir() -> PathBuf {
    env::var("HUBONE_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/var/lib/hubone"))
}

impl AdminAuth {
    fn new() -> Self {
        let password = env::var("HUBONE_ADMIN_PASSWORD")
            .ok()
            .filter(|password| !password.is_empty());
        Self {
            password,
            inner: Arc::new(Mutex::new(AdminAuthState {
                sessions: HashMap::new(),
                failed_logins: 0,
                blocked_until: None,
            })),
        }
    }

    async fn login(&self, password: &str) -> Result<String, (StatusCode, String)> {
        let expected = self.password.as_deref().ok_or_else(|| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "L’accès admin n’est pas configuré. Ajoute HUBONE_ADMIN_PASSWORD dans /etc/hubone/hubone.env, puis redémarre hubone.service.".to_owned(),
            )
        })?;
        if password.len() > 512 {
            return Err((
                StatusCode::UNAUTHORIZED,
                "Mot de passe admin incorrect.".into(),
            ));
        }
        let now = Instant::now();
        let mut inner = self.inner.lock().await;
        if inner.blocked_until.is_some_and(|until| until > now) {
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                "Trop de tentatives. Réessaie dans une minute.".into(),
            ));
        }
        if !constant_time_equal(expected.as_bytes(), password.as_bytes()) {
            inner.failed_logins = inner.failed_logins.saturating_add(1);
            if inner.failed_logins >= 8 {
                inner.blocked_until = Some(now + ADMIN_LOGIN_LOCKOUT);
                inner.failed_logins = 0;
            }
            return Err((
                StatusCode::UNAUTHORIZED,
                "Mot de passe admin incorrect.".into(),
            ));
        }

        inner.failed_logins = 0;
        inner.blocked_until = None;
        let token = random_session_token().map_err(|error| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Impossible de créer la session admin : {error}"),
            )
        })?;
        inner
            .sessions
            .insert(token.clone(), now + ADMIN_SESSION_TTL);
        Ok(token)
    }

    async fn authorized(&self, headers: &HeaderMap) -> bool {
        let Some(token) = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
        else {
            return false;
        };
        let now = Instant::now();
        let mut inner = self.inner.lock().await;
        inner.sessions.retain(|_, expires_at| *expires_at > now);
        inner
            .sessions
            .get(token)
            .is_some_and(|expires_at| *expires_at > now)
    }

    async fn logout(&self, headers: &HeaderMap) {
        if let Some(token) = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
        {
            self.inner.lock().await.sessions.remove(token);
        }
    }
}

fn constant_time_equal(expected: &[u8], provided: &[u8]) -> bool {
    let mut difference = expected.len() ^ provided.len();
    for index in 0..expected.len().max(provided.len()) {
        difference |= usize::from(
            expected.get(index).copied().unwrap_or(0) ^ provided.get(index).copied().unwrap_or(0),
        );
    }
    difference == 0
}

fn random_session_token() -> io::Result<String> {
    let mut bytes = [0_u8; 32];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn admin_url() -> String {
    if let Some(public_url) = env::var("HUBONE_PUBLIC_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
    {
        return format!("{}/admin", public_url.trim_end_matches('/'));
    }

    if env_flag("HUBONE_TLS_ENABLED") {
        let hostname = env::var("HUBONE_HOSTNAME").unwrap_or_else(|_| "hubone.local".into());
        return format!("https://{hostname}/admin");
    }

    let lan_ip = UdpSocket::bind("0.0.0.0:0")
        .and_then(|socket| {
            socket.connect("192.0.2.1:80")?;
            socket.local_addr()
        })
        .map(|address| address.ip().to_string())
        .unwrap_or_else(|_| "LAN_IP".to_owned());
    format!("http://{lan_ip}:8080/admin")
}

async fn setup_info() -> Json<SetupInfo> {
    Json(SetupInfo {
        configured: data_dir().join("setup-complete").is_file(),
        admin_url: admin_url(),
        root_ca_url: env_flag("HUBONE_TLS_ENABLED").then(|| {
            format!(
                "{}/api/setup/root-ca.cer",
                admin_url().trim_end_matches("/admin")
            )
        }),
    })
}

async fn setup_root_ca(State(state): State<AppState>) -> Result<Response, (StatusCode, String)> {
    let path = state.root_ca_certificate_der.ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            "Le certificat local n’est pas configuré.".to_owned(),
        )
    })?;
    let certificate = fs::read(path).map_err(|error| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Impossible de lire le certificat public HubOne : {error}"),
        )
    })?;
    Ok((
        AppendHeaders([
            (header::CONTENT_TYPE, "application/x-x509-ca-cert"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=hubone-local-root-ca.cer",
            ),
        ]),
        certificate,
    )
        .into_response())
}

async fn setup_qr() -> Response {
    let code = QrCode::new(admin_url().as_bytes()).expect("admin URL fits in a QR code");
    let svg = code.render::<svg::Color>().min_dimensions(220, 220).build();
    (
        AppendHeaders([(header::CONTENT_TYPE, "image/svg+xml")]),
        svg,
    )
        .into_response()
}

async fn complete_setup() -> Result<Json<SetupInfo>, (StatusCode, String)> {
    let path = data_dir();
    fs::create_dir_all(&path)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    fs::write(path.join("setup-complete"), b"configured\n")
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    Ok(setup_info().await)
}

async fn health(State(state): State<AppState>) -> Json<Health> {
    let sequence = *state.refresh.borrow();
    Json(Health {
        status: "ok",
        app: "HubOne",
        version: version(),
        identity_issuer: oidc_issuer(),
        refresh: sequence,
    })
}

async fn dashboard() -> Json<Dashboard> {
    Json(Dashboard {
        active_projects: 4,
        open_tasks: 12,
        focus_hours: 18.5,
        projects: vec![
            Project {
                name: "HubOne",
                description: "Tableau de bord pour projets et assistants IA",
                progress: 28,
                status: "En cours",
                color: "mint",
                next: "Premier prototype visible",
            },
            Project {
                name: "Maison connectée",
                description: "Centraliser les services du réseau local",
                progress: 64,
                status: "En cours",
                color: "blue",
                next: "Cartographier les appareils",
            },
            Project {
                name: "Recherche IA",
                description: "Explorer de nouvelles intégrations d’assistants",
                progress: 41,
                status: "À surveiller",
                color: "amber",
                next: "Comparer les connecteurs",
            },
            Project {
                name: "Atelier",
                description: "Petites idées à reprendre plus tard",
                progress: 12,
                status: "En pause",
                color: "violet",
                next: "Revoir les notes",
            },
        ],
    })
}

// The HTTP side only subscribes. Only the local service manager requests a refresh.
async fn kiosk_events(State(state): State<AppState>) -> impl IntoResponse {
    let events = WatchStream::new(state.refresh.subscribe()).map(|sequence| {
        let message = format!("{}/{sequence}", version());
        Ok::<_, Infallible>(Event::default().data(message))
    });
    (
        [("x-accel-buffering", "no")],
        Sse::new(events).keep_alive(KeepAlive::default()),
    )
}

async fn admin_login(
    State(state): State<AppState>,
    Json(request): Json<AdminLoginRequest>,
) -> Result<Json<AdminLoginResponse>, (StatusCode, Json<AdminApiError>)> {
    state
        .admin_auth
        .login(&request.password)
        .await
        .map(|token| {
            Json(AdminLoginResponse {
                token,
                expires_in: ADMIN_SESSION_TTL.as_secs(),
            })
        })
        .map_err(|(status, error)| (status, Json(AdminApiError { error })))
}

async fn admin_logout(State(state): State<AppState>, headers: HeaderMap) -> StatusCode {
    state.admin_auth.logout(&headers).await;
    StatusCode::NO_CONTENT
}

async fn mrlutin_media_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<mrlutin_media::Status>, (StatusCode, Json<AdminApiError>)> {
    if !state.admin_auth.authorized(&headers).await {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(AdminApiError {
                error: "Connecte-toi à l’administration HubOne pour gérer les connexions.".into(),
            }),
        ));
    }
    Ok(Json(state.mrlutin_media.status().await))
}

async fn mrlutin_media_diagnostics(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, Json<AdminApiError>)> {
    if !state.admin_auth.authorized(&headers).await {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(AdminApiError {
                error: "Connecte-toi à l’administration HubOne.".into(),
            }),
        ));
    }
    state
        .mrlutin_media
        .diagnostics()
        .await
        .map(|value| ([(header::CACHE_CONTROL, "no-store")], Json(value)).into_response())
        .map_err(|error| {
            (
                error.status,
                Json(AdminApiError {
                    error: error.message,
                }),
            )
        })
}

async fn mrlutin_media_start(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<mrlutin_media::Status>, (StatusCode, Json<AdminApiError>)> {
    if !state.admin_auth.authorized(&headers).await {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(AdminApiError {
                error: "Connecte-toi à l’administration HubOne pour gérer les connexions.".into(),
            }),
        ));
    }
    state
        .mrlutin_media
        .start()
        .await
        .map(Json)
        .map_err(|error| {
            (
                error.status,
                Json(AdminApiError {
                    error: error.message,
                }),
            )
        })
}

async fn mrlutin_media_disconnect(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<mrlutin_media::Status>, (StatusCode, Json<AdminApiError>)> {
    if !state.admin_auth.authorized(&headers).await {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(AdminApiError {
                error: "Connecte-toi à l’administration HubOne pour gérer les connexions.".into(),
            }),
        ));
    }
    state
        .mrlutin_media
        .disconnect()
        .await
        .map(Json)
        .map_err(|error| {
            (
                error.status,
                Json(AdminApiError {
                    error: error.message,
                }),
            )
        })
}

async fn mrlutin_media_qr(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, Json<AdminApiError>)> {
    if !state.admin_auth.authorized(&headers).await {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(AdminApiError {
                error: "Connecte-toi à l’administration HubOne pour gérer les connexions.".into(),
            }),
        ));
    }
    let svg = state.mrlutin_media.qr_svg().await.map_err(|error| {
        (
            error.status,
            Json(AdminApiError {
                error: error.message,
            }),
        )
    })?;
    Ok((
        AppendHeaders([(header::CONTENT_TYPE, "image/svg+xml")]),
        svg,
    )
        .into_response())
}

#[cfg(unix)]
fn listen_for_reload(refresh: watch::Sender<u64>) {
    use tokio::signal::unix::{signal, SignalKind};

    let mut reload = signal(SignalKind::user_defined1()).expect("cannot register SIGUSR1");
    tokio::spawn(async move {
        while reload.recv().await.is_some() {
            refresh.send_modify(|sequence| *sequence += 1);
        }
    });
}

fn admin_command(args: &[&str]) {
    let status = Command::new("/usr/bin/sudo").args(args).status();
    match status {
        Ok(result) if result.success() => {}
        Ok(result) => process::exit(result.code().unwrap_or(1)),
        Err(error) => {
            eprintln!("Impossible de lancer sudo ({error}).");
            process::exit(1);
        }
    }
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let installed = env::current_exe().is_ok_and(|p| p == Path::new("/opt/hubone/hubone"));
    dispatch(&args, installed, admin_command);
}

fn dispatch(args: &[&str], installed: bool, admin: impl FnOnce(&[&str])) {
    match args {
        [] if !installed => serve(),
        ["serve"] => serve(),
        [] | ["--help" | "-h"] => println!("{USAGE}"),
        ["--version" | "-V" | "version"] => {
            let link = io::stdout().is_terminal()
                && env::var("TERM").is_ok_and(|term| !term.is_empty() && term != "dumb");
            let label = version_label(version(), option_env!("HUBONE_COMMIT"), link);
            println!("{label}");
        }
        ["--version", "--raw"] => println!("{}", version()),
        ["update"] => admin(&["/opt/hubone/hubone-update"]),
        ["reload"] => {
            admin(&["/usr/bin/systemctl", "reload", "hubone.service"]);
            println!("Actualisation demandée.");
        }
        ["restart"] => {
            admin(&["/usr/bin/systemctl", "restart", "hubone-kiosk.service"]);
            println!("Kiosque relancé.");
        }
        _ => {
            eprintln!("{USAGE}");
            process::exit(2);
        }
    }
}

// Only the hashed assets served by the fallback can be reused across releases.
async fn no_store(mut response: Response) -> Response {
    let cache = HeaderValue::from_static("no-store, no-transform");
    response.headers_mut().insert(header::CACHE_CONTROL, cache);
    response
}

#[tokio::main]
async fn serve() {
    let address: SocketAddr = env::var("HUBONE_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8080".to_owned())
        .parse()
        .expect("HUBONE_BIND must be a valid socket address");
    let tls_enabled = env_flag("HUBONE_TLS_ENABLED");
    let mdns_enabled = env_flag("HUBONE_MDNS_ENABLED");
    let hostname = env::var("HUBONE_HOSTNAME").unwrap_or_else(|_| "hubone.local".into());
    if mdns_enabled && !tls_enabled {
        panic!("HUBONE_MDNS_ENABLED requires HUBONE_TLS_ENABLED=true");
    }
    if mdns_enabled {
        mdns::validate_hostname(&hostname).expect("HUBONE_HOSTNAME must be a valid .local name");
    }
    if mdns_enabled && address.port() != 443 {
        panic!("mDNS HubOne requires HTTPS on port 443 so https://hubone.local works without a port suffix");
    }

    let identity = tls_enabled.then(|| {
        local_tls::ensure_identity(&data_dir(), &hostname)
            .expect("could not create or load HubOne's local TLS identity")
    });

    let frontend = env::var("HUBONE_FRONTEND_DIR").unwrap_or_else(|_| "frontend/dist".to_owned());
    let index = format!("{frontend}/index.html");
    let (refresh, _) = watch::channel(0_u64);
    let state = AppState {
        refresh,
        gateway: codex_gateway::Gateway::new(data_dir())
            .expect("could not initialize Codex gateway"),
        mrlutin_media: mrlutin_media::MrlutinMedia::new(),
        admin_auth: AdminAuth::new(),
        voice: voice::Voice::new(data_dir())
            .expect("could not load kiosk approvals or voice configuration"),
        root_ca_certificate_der: identity
            .as_ref()
            .map(|identity| identity.root_certificate_der.clone()),
    };
    #[cfg(unix)]
    listen_for_reload(state.refresh.clone());

    let app = Router::new()
        .merge(voice::routes(state.clone()))
        .merge(codex_gateway::routes(state.clone()))
        .route("/api/kiosk/events", get(kiosk_events))
        .route("/api/health", get(health))
        .route("/api/dashboard", get(dashboard))
        .route("/api/setup", get(setup_info))
        .route("/api/setup/qr.svg", get(setup_qr))
        .route("/api/setup/root-ca.cer", get(setup_root_ca))
        .route("/api/setup/complete", post(complete_setup))
        .route("/api/admin/login", post(admin_login))
        .route("/api/admin/logout", post(admin_logout))
        .route("/api/integrations/mrlutin-media", get(mrlutin_media_status))
        .route(
            "/api/integrations/mrlutin-media/diagnostics",
            get(mrlutin_media_diagnostics),
        )
        .route(
            "/api/integrations/mrlutin-media/device",
            post(mrlutin_media_start),
        )
        .route(
            "/api/integrations/mrlutin-media/device/qr.svg",
            get(mrlutin_media_qr),
        )
        .route(
            "/api/integrations/mrlutin-media/disconnect",
            post(mrlutin_media_disconnect),
        )
        .with_state(state)
        .route_service("/", ServeFile::new(&index))
        .route_service("/index.html", ServeFile::new(&index))
        .route_service("/kiosk", ServeFile::new(&index))
        .route_service("/kiosk/", ServeFile::new(&index))
        .route_service("/admin", ServeFile::new(&index))
        .route_service("/admin/", ServeFile::new(&index))
        .layer(axum::middleware::map_response(no_store))
        .fallback_service(ServeDir::new(frontend));

    if let Some(identity) = identity {
        let config = RustlsConfig::from_pem_file(&identity.certificate, &identity.private_key)
            .await
            .expect("could not load HubOne's local TLS identity");

        let local_http_bind =
            env::var("HUBONE_LOCAL_HTTP_BIND").unwrap_or_else(|_| "127.0.0.1:8080".to_owned());
        if !local_http_bind.eq_ignore_ascii_case("off") {
            let local_address: SocketAddr = local_http_bind
                .parse()
                .expect("HUBONE_LOCAL_HTTP_BIND must be a socket address or 'off'");
            let local_listener = tokio::net::TcpListener::bind(local_address)
                .await
                .expect("failed to bind HubOne local HTTP listener");
            println!("HubOne local HTTP listener on http://{local_address}");
            let local_app = app.clone();
            tokio::spawn(async move {
                if let Err(error) = axum::serve(local_listener, local_app).await {
                    eprintln!("HubOne local HTTP listener stopped: {error}");
                }
            });
        }

        let listener =
            std::net::TcpListener::bind(address).expect("failed to bind HubOne HTTPS listener");
        listener
            .set_nonblocking(true)
            .expect("could not configure HubOne HTTPS listener");
        let server = axum_server::from_tcp_rustls(listener, config)
            .expect("could not initialize HubOne HTTPS listener");
        if mdns_enabled {
            mdns::start(hostname, address.port())
                .expect("could not start HubOne mDNS announcement");
        }
        println!("HubOne listening on https://{address}");
        server
            .serve(app.into_make_service())
            .await
            .expect("HubOne HTTPS server stopped unexpectedly");
    } else {
        let listener = tokio::net::TcpListener::bind(address)
            .await
            .expect("failed to bind HubOne HTTP listener");
        println!("HubOne listening on http://{address}");
        axum::serve(listener, app)
            .await
            .expect("HubOne HTTP server stopped unexpectedly");
    }
}

fn env_flag(name: &str) -> bool {
    env::var(name)
        .map(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_labels() {
        let sha = "13ed5be1a1330e7341095288838a79fb4e517176c73ecba5b87221d48a61e70a";
        assert_eq!(
            version_label("0.0.0-test.8", Some(sha), false),
            "HubOne v0.0.0 · Test 8 · Build (13ed5be)"
        );
        assert_eq!(
            version_label("1.2.3", Some(&sha[..40]), false),
            "HubOne v1.2.3 · Build (13ed5be)"
        );
        let linked = version_label("1.2.3", Some(sha), true);
        assert!(linked.contains(&format!("https://github.com/MrLutin/HubOne/commit/{sha}")));
        for missing in [None, Some(""), Some("bad")] {
            assert_eq!(
                version_label("1.2.3", missing, true),
                "HubOne v1.2.3 · Build local"
            );
        }
    }

    #[test]
    fn admin_commands_use_the_expected_targets() {
        let check = |command: &str, expected: &[&str]| {
            let mut called = false;
            dispatch(&[command], true, |args| {
                assert_eq!(args, expected);
                called = true;
            });
            assert!(called);
        };
        let systemctl = "/usr/bin/systemctl";
        check("update", &["/opt/hubone/hubone-update"]);
        check("reload", &[systemctl, "reload", "hubone.service"]);
        check("restart", &[systemctl, "restart", "hubone-kiosk.service"]);
    }
}
