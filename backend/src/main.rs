use axum::{
    extract::State,
    http::{header, HeaderValue, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        AppendHeaders, IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use qrcode::{render::svg, QrCode};
use serde::Serialize;
use std::{
    convert::Infallible,
    env, fs,
    io::{self, IsTerminal},
    net::{SocketAddr, UdpSocket},
    path::{Path, PathBuf},
    process::{self, Command},
};
use tokio::sync::watch;
use tokio_stream::{wrappers::WatchStream, StreamExt};
use tower_http::services::{ServeDir, ServeFile};

fn version() -> &'static str {
    option_env!("HUBONE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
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
}

fn data_dir() -> PathBuf {
    env::var("HUBONE_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/var/lib/hubone"))
}

fn admin_url() -> String {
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
    })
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

async fn health(State(refresh): State<watch::Sender<u64>>) -> Json<Health> {
    let sequence = *refresh.borrow();
    Json(Health {
        status: "ok",
        app: "HubOne",
        version: version(),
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
async fn kiosk_events(State(refresh): State<watch::Sender<u64>>) -> impl IntoResponse {
    let events = WatchStream::new(refresh.subscribe()).map(|sequence| {
        let message = format!("{}/{sequence}", version());
        Ok::<_, Infallible>(Event::default().data(message))
    });
    (
        [("x-accel-buffering", "no")],
        Sse::new(events).keep_alive(KeepAlive::default()),
    )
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

    let frontend = env::var("HUBONE_FRONTEND_DIR").unwrap_or_else(|_| "frontend/dist".to_owned());
    let index = format!("{frontend}/index.html");
    let (refresh, _) = watch::channel(0_u64);
    #[cfg(unix)]
    listen_for_reload(refresh.clone());

    let app = Router::new()
        .route("/api/kiosk/events", get(kiosk_events))
        .route("/api/health", get(health))
        .with_state(refresh)
        .route("/api/dashboard", get(dashboard))
        .route("/api/setup", get(setup_info))
        .route("/api/setup/qr.svg", get(setup_qr))
        .route("/api/setup/complete", post(complete_setup))
        .route_service("/", ServeFile::new(&index))
        .route_service("/index.html", ServeFile::new(&index))
        .route_service("/kiosk", ServeFile::new(&index))
        .route_service("/kiosk/", ServeFile::new(&index))
        .route_service("/admin", ServeFile::new(&index))
        .route_service("/admin/", ServeFile::new(&index))
        .layer(axum::middleware::map_response(no_store))
        .fallback_service(ServeDir::new(frontend));

    let listener = tokio::net::TcpListener::bind(address)
        .await
        .expect("failed to bind HubOne HTTP listener");
    println!("HubOne listening on http://{address}");
    axum::serve(listener, app)
        .await
        .expect("HubOne HTTP server stopped unexpectedly");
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
