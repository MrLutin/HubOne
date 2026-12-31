use axum::http::StatusCode;
use qrcode::{render::svg, QrCode};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env, fs,
    io::Write,
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{sync::Mutex, time::Instant};

const PREVIEW_ISSUER: &str = "https://id.backend-feature-account-port-uwtdgv.laravel.cloud";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

#[derive(Clone)]
pub struct MrlutinMedia {
    http: Client,
    issuer: String,
    client_id: Option<String>,
    inner: Arc<Mutex<Inner>>,
}

#[derive(Clone, Serialize)]
pub struct Status {
    pub configured: bool,
    pub connected: bool,
    pub phase: &'static str,
    pub issuer: String,
    pub account: Option<String>,
    pub user_code: Option<String>,
    pub verification_uri: Option<String>,
    pub verification_uri_complete: Option<String>,
    pub qr_svg: Option<String>,
    pub expires_at: Option<u64>,
    pub error: Option<String>,
}

pub struct FlowError {
    pub status: StatusCode,
    pub message: String,
}

struct Inner {
    generation: u64,
    status: Status,
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    device_authorization_endpoint: Option<String>,
    token_endpoint: String,
    userinfo_endpoint: Option<String>,
    #[serde(default)]
    scopes_supported: Vec<String>,
}

#[derive(Deserialize)]
struct DeviceAuthorization {
    device_code: String,
    user_code: String,
    verification_uri: String,
    verification_uri_complete: Option<String>,
    expires_in: u64,
    interval: Option<u64>,
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
}

#[derive(Deserialize)]
struct OAuthError {
    error: String,
    error_description: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct SavedConnection {
    issuer: String,
    account: Option<String>,
    access_token: String,
    refresh_token: Option<String>,
    expires_at: u64,
}

struct PendingFlow {
    generation: u64,
    device_code: String,
    token_endpoint: String,
    userinfo_endpoint: Option<String>,
    interval: Duration,
    deadline: Instant,
}

impl MrlutinMedia {
    pub fn new() -> Self {
        let issuer = env::var("HUBONE_OIDC_ISSUER")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| option_env!("HUBONE_OIDC_ISSUER").map(str::to_owned))
            .unwrap_or_else(|| PREVIEW_ISSUER.to_owned());
        let client_id = env::var("HUBONE_MRLUTIN_CLIENT_ID")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| option_env!("HUBONE_MRLUTIN_CLIENT_ID").map(str::to_owned));
        let configured = client_id.is_some();
        let saved = load_saved(&issuer);
        let status = match saved {
            Some(connection) if connection.expires_at > now_epoch() => Status {
                configured,
                connected: true,
                phase: "connected",
                issuer: issuer.clone(),
                account: connection.account,
                user_code: None,
                verification_uri: None,
                verification_uri_complete: None,
                qr_svg: None,
                expires_at: Some(connection.expires_at),
                error: None,
            },
            Some(connection) => Status {
                configured,
                connected: false,
                phase: "expired",
                issuer: issuer.clone(),
                account: connection.account,
                user_code: None,
                verification_uri: None,
                verification_uri_complete: None,
                qr_svg: None,
                expires_at: Some(connection.expires_at),
                error: Some("La session MrLutin Media a expiré. Reconnecte le compte.".into()),
            },
            None => Status {
                configured,
                connected: false,
                phase: if configured {
                    "disconnected"
                } else {
                    "needs_client_id"
                },
                issuer: issuer.clone(),
                account: None,
                user_code: None,
                verification_uri: None,
                verification_uri_complete: None,
                qr_svg: None,
                expires_at: None,
                error: None,
            },
        };

        Self {
            http: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(15))
                .build()
                .expect("cannot build HTTP client"),
            issuer,
            client_id,
            inner: Arc::new(Mutex::new(Inner {
                generation: 0,
                status,
            })),
        }
    }

    pub async fn status(&self) -> Status {
        let mut inner = self.inner.lock().await;
        if inner.status.connected
            && inner
                .status
                .expires_at
                .is_some_and(|expires| expires <= now_epoch())
        {
            inner.status.connected = false;
            inner.status.phase = "expired";
            inner.status.error =
                Some("La session MrLutin Media a expiré. Reconnecte le compte.".into());
        }
        let mut status = inner.status.clone();
        if status.phase == "pending" {
            status.qr_svg = render_qr(&status);
        }
        status
    }

    /// Read-only, admin-only diagnostic. Never serialize the saved credentials.
    pub async fn diagnostics(&self) -> Result<Value, FlowError> {
        let discovery: Value = self
            .http
            .get(format!(
                "{}/.well-known/openid-configuration",
                self.issuer.trim_end_matches('/')
            ))
            .send()
            .await
            .map_err(upstream_error)?
            .error_for_status()
            .map_err(upstream_error)?
            .json()
            .await
            .map_err(upstream_error)?;
        if discovery
            .get("issuer")
            .and_then(Value::as_str)
            .map(|s| s.trim_end_matches('/'))
            != Some(self.issuer.trim_end_matches('/'))
        {
            return Err(FlowError {
                status: StatusCode::BAD_GATEWAY,
                message: "L’issuer annoncé ne correspond pas à la configuration.".into(),
            });
        }
        let mut result = serde_json::json!({
            "discovery": redact(discovery.clone()),
            "requested_scopes": requested_scopes(&discovery.get("scopes_supported").and_then(Value::as_array).map(|scopes| scopes.iter().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>()).unwrap_or_default()).split_whitespace().collect::<Vec<_>>(),
            "userinfo": null,
            "userinfo_error": null,
            "jwks": null,
            "jwks_error": null,
            "note": "Métadonnées publiques et claims autorisés uniquement. Aucun jeton ni secret. Les scopes annoncés ne prouvent pas les permissions accordées."
        });
        let issuer_url = reqwest::Url::parse(&self.issuer).ok();
        for (field, metadata_key) in [("userinfo", "userinfo_endpoint"), ("jwks", "jwks_uri")] {
            let Some(endpoint) = discovery.get(metadata_key).and_then(Value::as_str) else {
                continue;
            };
            // A discovery document must not redirect bearer credentials to another origin.
            let allowed = reqwest::Url::parse(endpoint).ok().is_some_and(|url| {
                url.scheme() == "https"
                    && issuer_url
                        .as_ref()
                        .is_some_and(|issuer| url.origin() == issuer.origin())
            });
            let error_key = format!("{field}_error");
            if !allowed {
                result[&error_key] = Value::String("Endpoint externe à l’issuer refusé.".into());
                continue;
            }
            let mut request = self.http.get(endpoint);
            if field == "userinfo" {
                let Some(connection) =
                    load_saved(&self.issuer).filter(|c| c.expires_at > now_epoch())
                else {
                    result[&error_key] =
                        Value::String("Reconnecte le compte pour lire son profil.".into());
                    continue;
                };
                request = request.bearer_auth(connection.access_token);
            }
            match request.send().await {
                Ok(response) if response.status().is_success() => match response
                    .json::<Value>()
                    .await
                {
                    Ok(value) => result[field] = redact(value),
                    Err(_) => result[&error_key] = Value::String("Réponse JSON invalide.".into()),
                },
                Ok(response) => {
                    result[&error_key] =
                        Value::String(format!("HTTP {}", response.status().as_u16()))
                }
                Err(_) => result[&error_key] = Value::String("Endpoint injoignable.".into()),
            }
        }
        Ok(result)
    }

    pub async fn start(&self) -> Result<Status, FlowError> {
        let client_id = self.client_id.as_deref().ok_or_else(|| FlowError {
            status: StatusCode::SERVICE_UNAVAILABLE,
            message: "Le client OAuth public HubOne n’est pas configuré. Ajoute HUBONE_MRLUTIN_CLIENT_ID dans /etc/hubone/hubone.env, puis redémarre hubone.service.".into(),
        })?;

        let pending = {
            let inner = self.inner.lock().await;
            inner.status.phase == "pending"
                && inner
                    .status
                    .expires_at
                    .is_some_and(|expires| expires > now_epoch())
        };
        if pending {
            return Ok(self.status().await);
        }

        let discovery_url = format!(
            "{}/.well-known/openid-configuration",
            self.issuer.trim_end_matches('/')
        );
        let discovery: Discovery = self
            .http
            .get(discovery_url)
            .send()
            .await
            .map_err(upstream_error)?
            .error_for_status()
            .map_err(upstream_error)?
            .json()
            .await
            .map_err(upstream_error)?;

        if discovery.issuer.trim_end_matches('/') != self.issuer.trim_end_matches('/') {
            return Err(FlowError {
                status: StatusCode::BAD_GATEWAY,
                message: "L’issuer OIDC annoncé ne correspond pas à l’issuer configuré pour cette version de HubOne.".into(),
            });
        }
        let scopes = requested_scopes(&discovery.scopes_supported);
        let device_endpoint = discovery
            .device_authorization_endpoint
            .ok_or_else(|| FlowError {
                status: StatusCode::SERVICE_UNAVAILABLE,
                message: "Cet issuer OIDC n’annonce pas encore le Device Flow.".into(),
            })?;

        let response = self
            .http
            .post(device_endpoint)
            .form(&[("client_id", client_id), ("scope", scopes.as_str())])
            .send()
            .await
            .map_err(upstream_error)?;
        if !response.status().is_success() {
            return Err(oauth_error(response).await);
        }
        let authorization: DeviceAuthorization = response.json().await.map_err(upstream_error)?;
        let interval = authorization.interval.unwrap_or(5).max(5);
        let expires_at = now_epoch().saturating_add(authorization.expires_in);

        let generation = {
            let mut inner = self.inner.lock().await;
            inner.generation += 1;
            let generation = inner.generation;
            let status = Status {
                configured: true,
                connected: false,
                phase: "pending",
                issuer: self.issuer.clone(),
                account: None,
                user_code: Some(authorization.user_code),
                verification_uri: Some(authorization.verification_uri),
                verification_uri_complete: authorization.verification_uri_complete,
                qr_svg: None,
                expires_at: Some(expires_at),
                error: None,
            };
            inner.status = status.clone();
            generation
        };

        let flow = PendingFlow {
            generation,
            device_code: authorization.device_code,
            token_endpoint: discovery.token_endpoint,
            userinfo_endpoint: discovery.userinfo_endpoint,
            interval: Duration::from_secs(interval),
            deadline: Instant::now() + Duration::from_secs(authorization.expires_in),
        };
        let service = self.clone();
        let client_id = client_id.to_owned();
        tokio::spawn(async move { service.poll(flow, client_id).await });
        Ok(self.status().await)
    }

    pub async fn disconnect(&self) -> Result<Status, FlowError> {
        fs::remove_file(saved_path())
            .or_else(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(error)
                }
            })
            .map_err(|error| FlowError {
                status: StatusCode::INTERNAL_SERVER_ERROR,
                message: format!("Impossible d’effacer la connexion locale : {error}"),
            })?;

        let mut inner = self.inner.lock().await;
        inner.generation += 1;
        inner.status = Status {
            configured: self.client_id.is_some(),
            connected: false,
            phase: if self.client_id.is_some() {
                "disconnected"
            } else {
                "needs_client_id"
            },
            issuer: self.issuer.clone(),
            account: None,
            user_code: None,
            verification_uri: None,
            verification_uri_complete: None,
            qr_svg: None,
            expires_at: None,
            error: None,
        };
        Ok(inner.status.clone())
    }

    pub async fn qr_svg(&self) -> Result<String, FlowError> {
        let status = self.status().await;
        render_qr(&status).ok_or_else(|| FlowError {
            status: StatusCode::NOT_FOUND,
            message: "Aucune autorisation Device Flow n’est en cours.".into(),
        })
    }

    async fn poll(&self, mut flow: PendingFlow, client_id: String) {
        loop {
            tokio::time::sleep(flow.interval).await;
            if Instant::now() >= flow.deadline {
                self.finish_error(
                    flow.generation,
                    "expired",
                    "Le code de connexion a expiré. Réessaie.",
                )
                .await;
                return;
            }
            if !self.is_current(flow.generation).await {
                return;
            }

            let response = self
                .http
                .post(&flow.token_endpoint)
                .form(&[
                    ("grant_type", DEVICE_GRANT),
                    ("client_id", client_id.as_str()),
                    ("device_code", flow.device_code.as_str()),
                ])
                .send()
                .await;
            let response = match response {
                Ok(response) => response,
                Err(_) => continue,
            };

            if !response.status().is_success() {
                let error = response.json::<OAuthError>().await.ok();
                let error_code = error.as_ref().map(|error| error.error.as_str());
                match error_code {
                    Some("authorization_pending") => continue,
                    Some("slow_down") => {
                        flow.interval += Duration::from_secs(5);
                        continue;
                    }
                    Some("access_denied") => {
                        self.finish_error(
                            flow.generation,
                            "denied",
                            "La demande a été refusée dans MrLutin Media.",
                        )
                        .await;
                        return;
                    }
                    Some("expired_token") => {
                        self.finish_error(
                            flow.generation,
                            "expired",
                            "Le code de connexion a expiré. Réessaie.",
                        )
                        .await;
                        return;
                    }
                    _ => {
                        let message = error
                            .as_ref()
                            .and_then(|error| {
                                error
                                    .error_description
                                    .clone()
                                    .or_else(|| Some(error.error.clone()))
                            })
                            .unwrap_or_else(|| {
                                "Le serveur d’identité a refusé le jeton. Réessaie.".into()
                            });
                        self.finish_error(flow.generation, "error", &message).await;
                        return;
                    }
                }
            }

            let token: TokenReply = match response.json().await {
                Ok(token) => token,
                Err(_) => {
                    self.finish_error(
                        flow.generation,
                        "error",
                        "La réponse de jeton est invalide.",
                    )
                    .await;
                    return;
                }
            };
            let account = self
                .account_name(flow.userinfo_endpoint.as_deref(), &token.access_token)
                .await;
            let expires_at = now_epoch().saturating_add(token.expires_in.unwrap_or(3600));
            let saved = SavedConnection {
                issuer: self.issuer.clone(),
                account: account.clone(),
                access_token: token.access_token,
                refresh_token: token.refresh_token,
                expires_at,
            };
            if let Err(error) = save_connection(&saved) {
                self.finish_error(
                    flow.generation,
                    "error",
                    &format!(
                        "Compte autorisé, mais impossible de sauvegarder la connexion locale : {error}"
                    ),
                )
                .await;
                return;
            }

            let mut inner = self.inner.lock().await;
            if inner.generation == flow.generation {
                inner.status = Status {
                    configured: true,
                    connected: true,
                    phase: "connected",
                    issuer: self.issuer.clone(),
                    account,
                    user_code: None,
                    verification_uri: None,
                    verification_uri_complete: None,
                    qr_svg: None,
                    expires_at: Some(expires_at),
                    error: None,
                };
            }
            return;
        }
    }

    async fn account_name(&self, endpoint: Option<&str>, access_token: &str) -> Option<String> {
        let endpoint = endpoint?;
        let user: Value = self
            .http
            .get(endpoint)
            .bearer_auth(access_token)
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?
            .json()
            .await
            .ok()?;
        ["preferred_username", "name", "email", "sub"]
            .iter()
            .find_map(|key| user.get(*key).and_then(Value::as_str).map(str::to_owned))
    }

    async fn is_current(&self, generation: u64) -> bool {
        self.inner.lock().await.generation == generation
    }

    async fn finish_error(&self, generation: u64, phase: &'static str, message: &str) {
        let mut inner = self.inner.lock().await;
        if inner.generation == generation {
            inner.status.phase = phase;
            inner.status.connected = false;
            inner.status.error = Some(message.to_owned());
        }
    }
}

fn requested_scopes(supported: &[String]) -> String {
    let base = "openid profile email";
    if supported.iter().any(|scope| scope == "role") {
        format!("{base} role")
    } else {
        base.to_owned()
    }
}

fn upstream_error(error: reqwest::Error) -> FlowError {
    FlowError {
        status: StatusCode::BAD_GATEWAY,
        message: format!("Impossible de joindre le serveur d’identité : {error}"),
    }
}

async fn oauth_error(response: reqwest::Response) -> FlowError {
    let status = response.status();
    let error = response.json::<OAuthError>().await.ok();
    let message = error
        .and_then(|error| error.error_description.or(Some(error.error)))
        .unwrap_or_else(|| "Le serveur d’identité a refusé la demande de connexion.".into());
    FlowError {
        status: if status.is_server_error() {
            StatusCode::BAD_GATEWAY
        } else {
            StatusCode::BAD_REQUEST
        },
        message,
    }
}

fn saved_path() -> PathBuf {
    env::var("HUBONE_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/var/lib/hubone"))
        .join("mrlutin-media.json")
}

fn load_saved(issuer: &str) -> Option<SavedConnection> {
    let connection: SavedConnection = serde_json::from_slice(&fs::read(saved_path()).ok()?).ok()?;
    (connection.issuer.trim_end_matches('/') == issuer.trim_end_matches('/')).then_some(connection)
}

fn save_connection(connection: &SavedConnection) -> std::io::Result<()> {
    fs::create_dir_all(saved_path().parent().expect("saved path has a parent"))?;
    let path = saved_path();
    let temporary = path.with_extension("json.tmp");
    let contents = serde_json::to_vec(connection).map_err(std::io::Error::other)?;
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(&temporary)?;
    file.write_all(&contents)?;
    file.sync_all()?;
    fs::rename(temporary, path)
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn render_qr(status: &Status) -> Option<String> {
    let url = status
        .verification_uri_complete
        .as_deref()
        .or(status.verification_uri.as_deref())?;
    let code = QrCode::new(url.as_bytes()).ok()?;
    Some(code.render::<svg::Color>().min_dimensions(220, 220).build())
}

// Provider extensions may include credentials: strip them recursively before returning JSON.
fn redact(value: Value) -> Value {
    match value {
        Value::Object(entries) => Value::Object(
            entries
                .into_iter()
                .map(|(key, value)| {
                    let name = key.to_ascii_lowercase();
                    let secret = name.contains("token")
                        && !name.ends_with("endpoint")
                        && !name.ends_with("supported")
                        || name.contains("secret")
                        || name.contains("password")
                        || name == "device_code"
                        || name == "authorization";
                    (
                        key,
                        if secret {
                            Value::String("[masqué]".into())
                        } else {
                            redact(value)
                        },
                    )
                })
                .collect(),
        ),
        Value::Array(values) => Value::Array(values.into_iter().map(redact).collect()),
        value => value,
    }
}

#[cfg(test)]
mod diagnostic_tests {
    use super::*;
    #[test]
    fn requests_role_only_when_advertised() {
        assert_eq!(
            requested_scopes(&["openid".into(), "role".into()]),
            "openid profile email role"
        );
        assert_eq!(requested_scopes(&["openid".into()]), "openid profile email");
        assert_eq!(requested_scopes(&[]), "openid profile email");
    }
    #[test]
    fn redacts_nested_credentials_without_hiding_discovery() {
        let value = redact(
            serde_json::json!({"token_endpoint": "https://id.test/token",
            "nested": [{"access_token": "secret", "client_secret": "secret", "name": "Lutin"}]}),
        );
        assert_eq!(value["token_endpoint"], "https://id.test/token");
        assert_eq!(value["nested"][0]["access_token"], "[masqué]");
        assert_eq!(value["nested"][0]["client_secret"], "[masqué]");
        assert_eq!(value["nested"][0]["name"], "Lutin");
    }
}
