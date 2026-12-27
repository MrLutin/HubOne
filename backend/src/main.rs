use axum::{routing::get, Json, Router};
use serde::Serialize;
use std::{env, net::SocketAddr};
use tower_http::services::{ServeDir, ServeFile};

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

async fn health() -> Json<Health> {
    Json(Health {
        status: "ok",
        app: "HubOne",
        version: env!("CARGO_PKG_VERSION"),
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

#[tokio::main]
async fn main() {
    let address: SocketAddr = env::var("HUBONE_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8080".to_owned())
        .parse()
        .expect("HUBONE_BIND must be a valid socket address");

    let frontend = env::var("HUBONE_FRONTEND_DIR")
        .unwrap_or_else(|_| "frontend/dist".to_owned());
    let index = format!("{frontend}/index.html");

    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/dashboard", get(dashboard))
        .fallback_service(
            ServeDir::new(frontend).not_found_service(ServeFile::new(index)),
        );

    let listener = tokio::net::TcpListener::bind(address)
        .await
        .expect("failed to bind HubOne HTTP listener");
    println!("HubOne listening on http://{address}");
    axum::serve(listener, app)
        .await
        .expect("HubOne HTTP server stopped unexpectedly");
}
