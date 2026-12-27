use axum::{
    extract::State,
    http::{header, StatusCode},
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

const USAGE: &str = "hubone update     Installer la dernière version publiée
hubone reload     Actualiser le kiosque à l’écran
hubone restart    Redémarrer le navigateur en cas de blocage
hubone --version  Afficher la version";

#[derive(Serialize)]
struct Health {
    status: &'static str,
    app: &'static str,
    version: &'static str,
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
    format!("http://{lan_ip}:8080")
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

async fn health() -> Json<Health> {
    Json(Health {
        status: "ok",
        app: "HubOne",
        version: version(),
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
    Sse::new(events).keep_alive(KeepAlive::default())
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
    let mut args = env::args().skip(1);
    let command = args.next();
    let installed = env::current_exe().is_ok_and(|p| p == Path::new("/opt/hubone/hubone"));
    match (command.as_deref(), args.next()) {
        (None, None) if !installed => serve(),
        (Some("serve"), None) => serve(),
        (None | Some("--help" | "-h"), None) => println!("{USAGE}"),
        (Some("--version" | "-V"), None) => println!("HubOne {}", version()),
        (Some("update"), None) => admin_command(&["/opt/hubone/hubone-update"]),
        (Some("reload"), None) => {
            admin_command(&["/usr/bin/systemctl", "reload", "hubone.service"]);
            println!("Actualisation demandée.");
        }
        (Some("restart"), None) => {
            admin_command(&["/usr/bin/systemctl", "restart", "hubone-kiosk.service"]);
            println!("Kiosque relancé.");
        }
        _ => {
            eprintln!("{USAGE}");
            process::exit(2);
        }
    }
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
        .with_state(refresh)
        .route("/api/health", get(health))
        .route("/api/dashboard", get(dashboard))
        .route("/api/setup", get(setup_info))
        .route("/api/setup/qr.svg", get(setup_qr))
        .route("/api/setup/complete", post(complete_setup))
        .route_service("/kiosk", ServeFile::new(&index))
        .route_service("/kiosk/", ServeFile::new(&index))
        .fallback_service(ServeDir::new(frontend));

    let listener = tokio::net::TcpListener::bind(address)
        .await
        .expect("failed to bind HubOne HTTP listener");
    println!("HubOne listening on http://{address}");
    axum::serve(listener, app)
        .await
        .expect("HubOne HTTP server stopped unexpectedly");
}
