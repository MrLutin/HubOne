//! Approved kiosk microphones -> local STT -> local model -> audio returned to that kiosk.
use crate::{constant_time_equal, random_session_token, AppState};
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Extension, Path, Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{redirect::Policy, Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, Write},
    net::IpAddr,
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{Mutex, Semaphore};

const MAX_AUDIO: usize = 2 * 1024 * 1024;
const MAX_REPLY_AUDIO: usize = 6 * 1024 * 1024;
const PENDING_TTL: u64 = 15 * 60;
type ApiResult<T> = Result<Json<T>, ApiError>;

pub struct ApiError(StatusCode, &'static str);
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

fn internal(_: impl std::fmt::Display) -> ApiError {
    ApiError(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Impossible de sauvegarder les kiosques.",
    )
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Clone)]
pub struct Voice {
    devices: Arc<Mutex<Vec<Device>>>,
    path: PathBuf,
    config: Option<Config>,
    http: Client,
    busy: Arc<Semaphore>,
}

#[derive(Clone)]
struct Config {
    stt: Url,
    stt_key: String,
    llm: Url,
    llm_key: String,
    model: String,
    tts: Url,
}

#[derive(Clone, Serialize, Deserialize)]
struct Device {
    id: String,
    token: String,
    name: String,
    approved: bool,
    created_at: u64,
}

#[derive(Serialize)]
pub struct DeviceView {
    id: String,
    code: String,
    name: String,
    approved: bool,
    voice_enabled: bool,
}

#[derive(Deserialize)]
struct EnrollRequest {
    name: String,
}

#[derive(Serialize)]
struct Enrolled {
    token: String,
    #[serde(flatten)]
    device: DeviceView,
}

#[derive(Clone)]
struct ApprovedDevice;

#[derive(Serialize)]
struct VoiceReply {
    transcript: String,
    answer: String,
    audio_base64: String,
    audio_mime: &'static str,
}

// Endpoints are operator configuration, never supplied by a kiosk. Keep this
// initial implementation on the local network and never follow redirects.
fn local_url(value: &str) -> Result<Url, &'static str> {
    let url = Url::parse(value).map_err(|_| "URL vocale invalide")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("URL vocale invalide");
    }
    let host = url.host_str().ok_or("Hôte vocal manquant")?;
    let host = host.trim_matches(['[', ']']);
    let local = host
        .parse::<IpAddr>()
        .map(|ip| match ip {
            IpAddr::V4(ip) => ip.is_private() || ip.is_loopback(),
            IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local(),
        })
        .unwrap_or_else(|_| host == "localhost" || host.ends_with(".local") || !host.contains('.'));
    if !local || url.query().is_some() || url.fragment().is_some() {
        return Err("Les services vocaux doivent être sur le réseau local");
    }
    Ok(url)
}

impl Config {
    fn from_env() -> Result<Option<Self>, &'static str> {
        if !crate::env_flag("HUBONE_VOICE_ENABLED") {
            return Ok(None);
        }
        let required = |name| {
            env::var(name)
                .ok()
                .filter(|v| !v.trim().is_empty())
                .ok_or("Configuration vocale incomplète")
        };
        Ok(Some(Self {
            stt: local_url(&required("HUBONE_VOICE_STT_URL")?)?,
            stt_key: env::var("HUBONE_VOICE_STT_API_KEY").unwrap_or_default(),
            llm: local_url(&required("HUBONE_VOICE_LLM_URL")?)?,
            llm_key: env::var("HUBONE_VOICE_LLM_API_KEY").unwrap_or_default(),
            model: required("HUBONE_VOICE_LLM_MODEL")?,
            tts: local_url(&required("HUBONE_VOICE_TTS_URL")?)?,
        }))
    }
}

impl Voice {
    pub fn new(directory: PathBuf) -> io::Result<Self> {
        let path = directory.join("kiosks.json");
        let devices = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        let config = Config::from_env().map_err(io::Error::other)?;
        Ok(Self {
            devices: Arc::new(Mutex::new(devices)),
            path,
            config,
            http: Client::builder()
                .no_proxy()
                .redirect(Policy::none())
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(90))
                .build()
                .map_err(io::Error::other)?,
            busy: Arc::new(Semaphore::new(1)),
        })
    }

    fn view(&self, device: &Device) -> DeviceView {
        DeviceView {
            id: device.id.clone(),
            code: device.id[..8].to_ascii_uppercase(),
            name: device.name.clone(),
            approved: device.approved,
            voice_enabled: self.config.is_some(),
        }
    }

    fn save(&self, devices: &[Device]) -> io::Result<()> {
        let directory = self
            .path
            .parent()
            .ok_or_else(|| io::Error::other("No data directory"))?;
        fs::create_dir_all(directory)?;
        let temporary = directory.join(format!(".kiosks-{}.tmp", random_session_token()?));
        let result = (|| {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&temporary)?;
            file.write_all(&serde_json::to_vec(devices)?)?;
            file.sync_all()?;
            fs::rename(&temporary, &self.path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }

    async fn find(&self, headers: &HeaderMap) -> Option<Device> {
        let token = headers
            .get(header::AUTHORIZATION)?
            .to_str()
            .ok()?
            .strip_prefix("Bearer ")?;
        if token.len() != 64 {
            return None;
        }
        self.devices
            .lock()
            .await
            .iter()
            .find(|device| {
                (device.approved || now().saturating_sub(device.created_at) < PENDING_TTL)
                    && constant_time_equal(device.token.as_bytes(), token.as_bytes())
            })
            .cloned()
    }
}

pub fn routes(state: AppState) -> Router<AppState> {
    let protected = Router::new()
        .route(
            "/api/kiosk/voice",
            post(converse).layer(DefaultBodyLimit::max(MAX_AUDIO)),
        )
        .route_layer(middleware::from_fn_with_state(state, protect_voice));
    Router::new()
        .route("/api/kiosk/enroll", post(enroll))
        .route("/api/kiosk/device", get(device_status))
        .route("/api/admin/kiosks", get(list_devices))
        .route("/api/admin/kiosks/{id}/approve", post(approve))
        .route("/api/admin/kiosks/{id}/revoke", post(revoke))
        .merge(protected)
}

async fn enroll(
    State(state): State<AppState>,
    Json(input): Json<EnrollRequest>,
) -> ApiResult<Enrolled> {
    if state.admin_auth.password.is_none() {
        return Err(ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "Configure d’abord le mot de passe admin.",
        ));
    }
    let name: String = input
        .name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(48)
        .collect();
    if name.is_empty() {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Donne un nom à ce kiosque.",
        ));
    }
    let mut devices = state.voice.devices.lock().await;
    let mut next = devices.clone();
    next.retain(|d| d.approved || now().saturating_sub(d.created_at) < PENDING_TTL);
    if next.iter().filter(|d| !d.approved).count() >= 16 || next.len() >= 80 {
        return Err(ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "Trop de kiosques en attente. Réessaie plus tard.",
        ));
    }
    let device = Device {
        id: random_session_token().map_err(internal)?[..16].to_owned(),
        token: random_session_token().map_err(internal)?,
        name,
        approved: false,
        created_at: now(),
    };
    next.push(device.clone());
    state.voice.save(&next).map_err(internal)?;
    *devices = next;
    Ok(Json(Enrolled {
        token: device.token.clone(),
        device: state.voice.view(&device),
    }))
}

async fn device_status(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<DeviceView> {
    let device = state.voice.find(&headers).await.ok_or(ApiError(
        StatusCode::UNAUTHORIZED,
        "Ce kiosque a été révoqué ou sa demande a expiré. Relie-le à nouveau.",
    ))?;
    Ok(Json(state.voice.view(&device)))
}

async fn admin(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    if !state.admin_auth.authorized(headers).await {
        return Err(ApiError(
            StatusCode::UNAUTHORIZED,
            "Connecte-toi à l’administration.",
        ));
    }
    Ok(())
}

async fn list_devices(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Vec<DeviceView>> {
    admin(&state, &headers).await?;
    Ok(Json(
        state
            .voice
            .devices
            .lock()
            .await
            .iter()
            .filter(|d| d.approved || now().saturating_sub(d.created_at) < PENDING_TTL)
            .map(|d| state.voice.view(d))
            .collect(),
    ))
}

async fn approve(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<DeviceView> {
    admin(&state, &headers).await?;
    let mut devices = state.voice.devices.lock().await;
    let mut next = devices.clone();
    if next.iter().filter(|d| d.approved).count() >= 64 {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "La limite de kiosques approuvés est atteinte.",
        ));
    }
    let device = next
        .iter_mut()
        .find(|d| d.id == id && (d.approved || now().saturating_sub(d.created_at) < PENDING_TTL))
        .ok_or(ApiError(
            StatusCode::NOT_FOUND,
            "Kiosque introuvable ou demande expirée.",
        ))?;
    device.approved = true;
    let view = state.voice.view(device);
    state.voice.save(&next).map_err(internal)?;
    *devices = next;
    Ok(Json(view))
}

async fn revoke(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    admin(&state, &headers).await?;
    let mut devices = state.voice.devices.lock().await;
    let next: Vec<_> = devices.iter().filter(|d| d.id != id).cloned().collect();
    state.voice.save(&next).map_err(internal)?;
    *devices = next;
    Ok(Json(json!({ "revoked": true })))
}

async fn protect_voice(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(device) = state.voice.find(request.headers()).await else {
        return ApiError(StatusCode::UNAUTHORIZED, "Relie ce kiosque au serveur.").into_response();
    };
    if !device.approved {
        return ApiError(
            StatusCode::FORBIDDEN,
            "Ce kiosque attend l’approbation de l’admin.",
        )
        .into_response();
    }
    if state.voice.config.is_none() {
        return ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "Les services vocaux ne sont pas encore configurés.",
        )
        .into_response();
    }
    if request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .is_some_and(|length| length > MAX_AUDIO as u64)
    {
        return ApiError(
            StatusCode::PAYLOAD_TOO_LARGE,
            "L’enregistrement dépasse la limite de 2 Mo.",
        )
        .into_response();
    }
    // Reserve capacity before reading an upload, not only before inference.
    let Ok(_permit) = state.voice.busy.clone().try_acquire_owned() else {
        return ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "Morwintar répond déjà à un appareil. Réessaie dans un instant.",
        )
        .into_response();
    };
    request.extensions_mut().insert(ApprovedDevice);
    match tokio::time::timeout(Duration::from_secs(180), next.run(request)).await {
        Ok(response) => response,
        Err(_) => ApiError(
            StatusCode::GATEWAY_TIMEOUT,
            "La conversation a pris trop de temps. Réessaie.",
        )
        .into_response(),
    }
}

async fn bounded(response: reqwest::Response, limit: usize) -> Result<Vec<u8>, ApiError> {
    if !response.status().is_success() {
        return Err(ApiError(
            StatusCode::BAD_GATEWAY,
            "Un service vocal local a refusé la requête.",
        ));
    }
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(ApiError(
            StatusCode::BAD_GATEWAY,
            "La réponse du service vocal est trop volumineuse.",
        ));
    }
    let mut response = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(upstream)? {
        if bytes.len() + chunk.len() > limit {
            return Err(ApiError(
                StatusCode::BAD_GATEWAY,
                "La réponse du service vocal est trop volumineuse.",
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn upstream(_: impl std::fmt::Display) -> ApiError {
    ApiError(
        StatusCode::BAD_GATEWAY,
        "Service vocal injoignable. Vérifie ScribeCrate, LM Studio et Piper.",
    )
}

fn audio_type(headers: &HeaderMap) -> Option<(&'static str, &'static str)> {
    match headers
        .get(header::CONTENT_TYPE)?
        .to_str()
        .ok()?
        .split(';')
        .next()?
        .trim()
    {
        "audio/webm" => Some(("audio/webm", "webm")),
        "audio/ogg" => Some(("audio/ogg", "ogg")),
        "audio/mp4" => Some(("audio/mp4", "mp4")),
        "audio/wav" | "audio/x-wav" => Some(("audio/wav", "wav")),
        _ => None,
    }
}

async fn converse(
    State(state): State<AppState>,
    Extension(_): Extension<ApprovedDevice>,
    headers: HeaderMap,
    audio: Bytes,
) -> ApiResult<VoiceReply> {
    let config = state.voice.config.as_ref().ok_or(ApiError(
        StatusCode::SERVICE_UNAVAILABLE,
        "Services vocaux indisponibles.",
    ))?;
    let (mime, extension) = audio_type(&headers).ok_or(ApiError(
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "Format audio non pris en charge. Utilise un navigateur récent.",
    ))?;
    if audio.len() < 64 {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Enregistrement vide ou trop court.",
        ));
    }
    let boundary = format!("hubone{}", random_session_token().map_err(internal)?);
    let mut body = Vec::new();
    for (name, value) in [
        ("model", "whisper-1"),
        ("language", "fr"),
        ("response_format", "json"),
        ("beam", "5"),
        ("prompt", "Conversation en français avec Morwintar."),
    ] {
        write!(
            body,
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        )
        .map_err(internal)?;
    }
    write!(body, "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"voice.{extension}\"\r\nContent-Type: {mime}\r\n\r\n").map_err(internal)?;
    body.extend_from_slice(&audio);
    write!(body, "\r\n--{boundary}--\r\n").map_err(internal)?;
    let mut request = state
        .voice
        .http
        .post(config.stt.clone())
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body);
    if !config.stt_key.is_empty() {
        request = request.bearer_auth(&config.stt_key);
    }
    let transcript: Value = serde_json::from_slice(
        &bounded(request.send().await.map_err(upstream)?, 128 * 1024).await?,
    )
    .map_err(upstream)?;
    let transcript = transcript["text"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    if transcript.is_empty() {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Aucune parole reconnue. Réessaie en parlant plus près du micro.",
        ));
    }
    if transcript.len() > 16 * 1024 {
        return Err(ApiError(
            StatusCode::BAD_GATEWAY,
            "Transcription trop longue.",
        ));
    }
    let mut request = state.voice.http.post(config.llm.clone()).json(&json!({
        "model": config.model, "stream": false, "max_tokens": 1024, "reasoning_effort": "low",
        "messages": [
            {"role": "system", "content": "Tu es Morwintar, l’assistant personnel du foyer. Réponds en français, en une à trois phrases naturelles destinées à être lues à voix haute, sans Markdown. Tu n’as aucun outil : ne prétends pas avoir exécuté une action ou vérifié un appareil."},
            {"role": "user", "content": transcript}
        ]
    }));
    if !config.llm_key.is_empty() {
        request = request.bearer_auth(&config.llm_key);
    }
    let result: Value = serde_json::from_slice(
        &bounded(request.send().await.map_err(upstream)?, 256 * 1024).await?,
    )
    .map_err(upstream)?;
    let answer = result["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    if answer.is_empty() || answer.contains("<think>") || answer.chars().count() > 2000 {
        return Err(ApiError(
            StatusCode::BAD_GATEWAY,
            "Le modèle n’a pas renvoyé de réponse vocale exploitable.",
        ));
    }
    let audio = bounded(
        state
            .voice
            .http
            .post(config.tts.clone())
            .json(&json!({"text": answer}))
            .send()
            .await
            .map_err(upstream)?,
        MAX_REPLY_AUDIO,
    )
    .await?;
    if !audio.starts_with(b"RIFF") || audio.get(8..12) != Some(b"WAVE") {
        return Err(ApiError(
            StatusCode::BAD_GATEWAY,
            "Piper n’a pas renvoyé un fichier audio WAV valide.",
        ));
    }
    Ok(Json(VoiceReply {
        transcript,
        answer,
        audio_base64: STANDARD.encode(audio),
        audio_mime: "audio/wav",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_stay_local_without_credentials_or_redirect_targets() {
        for value in [
            "http://127.0.0.1:9000/v1/audio/transcriptions",
            "http://192.168.1.20:1234/v1/chat/completions",
            "http://piper:5000/synthesize",
            "https://hubone.local/api",
        ] {
            assert!(local_url(value).is_ok(), "{value}");
        }
        for value in [
            "https://api.openai.com/v1",
            "http://8.8.8.8/",
            "file:///tmp/file",
            "http://user:password@localhost/",
            "http://localhost/?secret=1",
        ] {
            assert!(local_url(value).is_err(), "{value}");
        }
    }

    #[test]
    fn browser_recording_types_are_explicit() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            "audio/webm;codecs=opus".parse().unwrap(),
        );
        assert_eq!(audio_type(&headers), Some(("audio/webm", "webm")));
        headers.insert(header::CONTENT_TYPE, "audio/mp4".parse().unwrap());
        assert_eq!(audio_type(&headers), Some(("audio/mp4", "mp4")));
        headers.insert(header::CONTENT_TYPE, "text/html".parse().unwrap());
        assert_eq!(audio_type(&headers), None);
    }
}
