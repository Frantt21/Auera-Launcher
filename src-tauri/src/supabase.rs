use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use rand::RngCore;
use reqwest::blocking::{Client, RequestBuilder};
use reqwest::header::ACCEPT;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use url::Url;

use crate::config;
use crate::folders::Folder;
use crate::model::{same_game_identity, unix_millis, unix_now, Game};
use crate::prefs::Prefs;

const SYNC_TABLE: &str = "auera_sync";
const SYNC_VERSION: u32 = 2;
pub const AUTH_REDIRECT_URL: &str = "auera://auth/callback";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CloudUser {
    pub id: String,
    pub email: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub nickname: String,
    pub display_name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CloudPlaying {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub since: i64,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct CloudStatus {
    pub configured: bool,
    pub signed_in: bool,
    pub user: Option<CloudUser>,
    pub last_sync_at: Option<i64>,
    pub syncing: bool,
    pub error: Option<String>,
    pub playing: Option<CloudPlaying>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SignUpResult {
    pub signed_in: bool,
    pub needs_confirmation: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct SignUpOutcome {
    pub signed_in: bool,
    pub needs_confirmation: bool,
    pub status: CloudStatus,
}

#[derive(Clone, Debug, Serialize)]
pub struct AuthCallbackOutcome {
    pub status: CloudStatus,
    pub confirmed: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CloudSnapshot {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub games: Vec<Game>,
    #[serde(default)]
    pub folders: Vec<Folder>,
    #[serde(default)]
    pub prefs: Prefs,
    /// Borrados locales que deben propagarse a otros equipos.
    #[serde(default)]
    pub deleted_games: HashMap<String, i64>,
    /// Ajustes de integraciones que deben viajar entre equipos.
    #[serde(default)]
    pub minecraft_enabled: Option<bool>,
    #[serde(default)]
    pub minecraft_updated_at: i64,
}

impl Default for CloudSnapshot {
    fn default() -> Self {
        Self {
            version: SYNC_VERSION,
            games: Vec::new(),
            folders: Vec::new(),
            prefs: Prefs::default(),
            deleted_games: HashMap::new(),
            minecraft_enabled: None,
            minecraft_updated_at: 0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Session {
    access_token: String,
    refresh_token: String,
    expires_at: i64,
    user: CloudUser,
    #[serde(default)]
    last_sync_at: Option<i64>,
}

#[derive(Clone, Serialize, Deserialize)]
struct PendingAuth {
    verifier: String,
    #[serde(default)]
    created_at: i64,
}

#[derive(Default)]
struct SyncInfo {
    syncing: bool,
    last_sync_at: Option<i64>,
    error: Option<String>,
}

struct CloudInner {
    url: String,
    key: String,
    client: Client,
    session_path: PathBuf,
    pending_path: PathBuf,
    session: Mutex<Option<Session>>,
    sync: Mutex<SyncInfo>,
    presence: Mutex<Option<CloudPlaying>>,
    presence_io: Mutex<()>,
    presence_closed: AtomicBool,
}

#[derive(Clone)]
pub struct Cloud {
    inner: Arc<CloudInner>,
}

#[derive(Deserialize)]
struct RawUser {
    id: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    user_metadata: Option<Value>,
}

#[derive(Deserialize)]
struct RemoteRow {
    #[serde(default)]
    payload: Option<CloudSnapshot>,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    nickname: Option<String>,
    #[serde(default)]
    playing_game_id: Option<String>,
    #[serde(default)]
    playing_game_title: Option<String>,
    #[serde(default)]
    playing_since: Option<i64>,
    #[serde(default)]
    presence_updated_at: Option<i64>,
}

impl RemoteRow {
    fn playing(&self) -> Option<CloudPlaying> {
        let id = self
            .playing_game_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())?;
        Some(CloudPlaying {
            id: id.to_string(),
            title: self.playing_game_title.clone().unwrap_or_default(),
            since: self.playing_since.unwrap_or(0),
            updated_at: self.presence_updated_at.unwrap_or(0),
        })
    }
}

impl Cloud {
    pub fn new() -> Self {
        let url = config::supabase_url().trim().trim_end_matches('/').to_string();
        let key = config::supabase_publishable_key().trim().to_string();
        let client = Client::builder()
            .timeout(Duration::from_secs(25))
            .user_agent("Auera/0.1")
            .build()
            .unwrap_or_else(|_| Client::new());
        let session_path = config::data_dir().join("cloud_session.json");
        let pending_path = config::data_dir().join("cloud_pending.json");
        let session = fs::read_to_string(&session_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Session>(&raw).ok());
        let last_sync_at = session.as_ref().and_then(|session| session.last_sync_at);
        Self {
            inner: Arc::new(CloudInner {
                url,
                key,
                client,
                session_path,
                pending_path,
                session: Mutex::new(session),
                sync: Mutex::new(SyncInfo {
                    syncing: false,
                    last_sync_at,
                    error: None,
                }),
                presence: Mutex::new(None),
                presence_io: Mutex::new(()),
                presence_closed: AtomicBool::new(false),
            }),
        }
    }

    pub fn configured(&self) -> bool {
        !self.inner.url.is_empty() && !self.inner.key.is_empty()
    }

    pub fn status(&self) -> CloudStatus {
        let session = self.inner.session.lock().unwrap().clone();
        let sync = self.inner.sync.lock().unwrap();
        CloudStatus {
            configured: self.configured(),
            signed_in: session.is_some(),
            user: session.as_ref().map(|session| session.user.clone()),
            last_sync_at: sync
                .last_sync_at
                .or_else(|| session.as_ref().and_then(|session| session.last_sync_at)),
            syncing: sync.syncing,
            error: sync.error.clone(),
            playing: self.inner.presence.lock().unwrap().clone(),
        }
    }

    pub fn begin_sync(&self) -> bool {
        let mut sync = self.inner.sync.lock().unwrap();
        if sync.syncing {
            return false;
        }
        sync.syncing = true;
        sync.error = None;
        true
    }

    pub fn finish_sync(&self, result: Result<(), String>) {
        let mut sync = self.inner.sync.lock().unwrap();
        sync.syncing = false;
        match result {
            Ok(()) => {
                let now = unix_millis();
                sync.last_sync_at = Some(now);
                sync.error = None;
                drop(sync);
                let mut session = self.inner.session.lock().unwrap();
                if let Some(current) = session.as_mut() {
                    current.last_sync_at = Some(now);
                    let _ = write_session(&self.inner.session_path, current);
                }
            }
            Err(error) => {
                sync.error = Some(error);
            }
        }
    }

    pub fn sign_in(&self, email: &str, password: &str) -> Result<(), String> {
        self.ensure_configured()?;
        let email = validate_email(email)?;
        if password.is_empty() {
            return Err("Introduce tu contraseña".to_string());
        }
        let (status, text) = self.auth_post(
            "/auth/v1/token?grant_type=password",
            &json!({ "email": email, "password": password }),
        )?;
        if !is_success(status) {
            return Err(api_error(status, &text));
        }
        let value = parse_json(&text)?;
        let session = session_from_value(&value, None)?;
        self.store_session(session)
    }

    fn username_available(&self, username: &str) -> Result<bool, String> {
        let (status, text) = self.auth_post(
            "/rest/v1/rpc/auera_username_available",
            &json!({ "candidate": username }),
        )?;
        if status == 404 {
            return Ok(true);
        }
        if !is_success(status) {
            return Err(api_error(status, &text));
        }
        match text.trim() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err("No se pudo comprobar si el nombre de usuario está disponible".to_string()),
        }
    }

    pub fn sign_up(
        &self,
        email: &str,
        password: &str,
        password_confirm: &str,
        username: &str,
        nickname: &str,
    ) -> Result<SignUpResult, String> {
        self.ensure_configured()?;
        let email = validate_email(email)?;
        validate_new_password(password)?;
        if password != password_confirm {
            return Err("Las contraseñas no coinciden".to_string());
        }
        let username = validate_username(username)?;
        let nickname = validate_nickname(nickname)?;
        if !self.username_available(&username)? {
            return Err("Ese nombre de usuario ya está en uso".to_string());
        }
        let (verifier, challenge) = generate_pkce();
        let pending = PendingAuth {
            verifier,
            created_at: unix_millis(),
        };
        write_private_json(&self.inner.pending_path, &pending)?;
        let path = format!(
            "/auth/v1/signup?redirect_to={}",
            percent_encoding::utf8_percent_encode(
                AUTH_REDIRECT_URL,
                percent_encoding::NON_ALPHANUMERIC,
            )
        );
        let (status, text) = self.auth_post(
            &path,
            &json!({
                "email": email,
                "password": password,
                "data": {
                    "username": username,
                    "nickname": nickname,
                    "display_name": nickname,
                },
                "code_challenge": challenge,
                "code_challenge_method": "s256",
            }),
        )?;
        if !is_success(status) {
            let _ = fs::remove_file(&self.inner.pending_path);
            return Err(api_error(status, &text));
        }
        let value = parse_json(&text)?;
        if value.get("access_token").and_then(Value::as_str).is_some() {
            let _ = fs::remove_file(&self.inner.pending_path);
            let session = session_from_value(&value, None)?;
            self.store_session(session)?;
            Ok(SignUpResult {
                signed_in: true,
                needs_confirmation: false,
            })
        } else {
            Ok(SignUpResult {
                signed_in: false,
                needs_confirmation: true,
            })
        }
    }

    /// Completa el enlace de verificación de correo (`auera://auth/callback...`).
    /// Acepta el código PKCE, `token_hash` o los tokens del flujo implícito.
    pub fn complete_auth_callback(&self, raw_url: &str) -> Result<(), String> {
        self.ensure_configured()?;
        let params = parse_auth_callback(raw_url)?;
        if let Some(error) = params
            .get("error_description")
            .or_else(|| params.get("error"))
            .or_else(|| params.get("error_code"))
        {
            return Err(translate_error(error, 400));
        }

        if let Some(code) = params.get("code") {
            let pending = load_pending(&self.inner.pending_path)?;
            let (status, text) = self.auth_post(
                "/auth/v1/token?grant_type=pkce",
                &json!({ "auth_code": code, "code_verifier": pending.verifier }),
            )?;
            let _ = fs::remove_file(&self.inner.pending_path);
            if !is_success(status) {
                return Err(api_error(status, &text));
            }
            let value = parse_json(&text)?;
            let session = session_from_value(&value, None)?;
            return self.store_session(session);
        }

        if let Some(token_hash) = params.get("token_hash") {
            let _pending = load_pending(&self.inner.pending_path)?;
            let kind = params
                .get("type")
                .map(String::as_str)
                .unwrap_or("signup");
            let kind = if kind == "email" { "signup" } else { kind };
            let (status, text) = self.auth_post(
                "/auth/v1/verify",
                &json!({ "type": kind, "token_hash": token_hash }),
            )?;
            if !is_success(status) {
                return Err(api_error(status, &text));
            }
            let value = parse_json(&text)?;
            let session = session_from_value(&value, None)?;
            let _ = fs::remove_file(&self.inner.pending_path);
            return self.store_session(session);
        }

        if let (Some(access), Some(refresh)) =
            (params.get("access_token"), params.get("refresh_token"))
        {
            let _pending = load_pending(&self.inner.pending_path)?;
            let expires_at = params
                .get("expires_in")
                .and_then(|value| value.parse::<i64>().ok())
                .map(|seconds| unix_now() + seconds)
                .unwrap_or_else(|| unix_now() + 3600);
            let raw_user = self.fetch_user(access)?;
            let session = Session {
                access_token: access.clone(),
                refresh_token: refresh.to_string(),
                expires_at,
                user: user_from_raw(raw_user),
                last_sync_at: None,
            };
            let _ = fs::remove_file(&self.inner.pending_path);
            return self.store_session(session);
        }

        Err("El enlace de verificación no contiene una sesión válida. Solicita un correo nuevo.".to_string())
    }

    pub fn set_error(&self, error: String) {
        self.inner.sync.lock().unwrap().error = Some(error);
    }

    pub fn sign_out(&self) -> Result<(), String> {
        let session = self.inner.session.lock().unwrap().clone();
        if let Some(session) = session {
            let _ = self.set_presence(None);
            let _ = self.auth_post_with_token(
                "/auth/v1/logout",
                &session.access_token,
                &json!({}),
            );
        }
        *self.inner.session.lock().unwrap() = None;
        *self.inner.presence.lock().unwrap() = None;
        let _ = fs::remove_file(&self.inner.session_path);
        let mut sync = self.inner.sync.lock().unwrap();
        sync.syncing = false;
        sync.last_sync_at = None;
        sync.error = None;
        Ok(())
    }

    pub fn access_token(&self) -> Result<String, String> {
        let current = self
            .inner
            .session
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "Inicia sesión para sincronizar".to_string())?;
        if current.expires_at > unix_now() + 60 {
            return Ok(current.access_token);
        }
        let (status, text) = self.auth_post(
            "/auth/v1/token?grant_type=refresh_token",
            &json!({ "refresh_token": current.refresh_token }),
        )?;
        if !is_success(status) {
            if status == 400 || status == 401 {
                *self.inner.session.lock().unwrap() = None;
                let _ = fs::remove_file(&self.inner.session_path);
                return Err("La sesión ha caducado. Vuelve a iniciar sesión.".to_string());
            }
            return Err(api_error(status, &text));
        }
        let value = parse_json(&text)?;
        let session = session_from_value(&value, Some(&current.refresh_token))?;
        let token = session.access_token.clone();
        self.store_session(session)?;
        Ok(token)
    }

    pub fn user(&self) -> Option<CloudUser> {
        self.inner
            .session
            .lock()
            .unwrap()
            .as_ref()
            .map(|session| session.user.clone())
    }

    pub fn pull(&self, token: &str, user_id: &str) -> Result<Option<CloudSnapshot>, String> {
        let path = format!(
            "/rest/v1/{SYNC_TABLE}?select=payload,username,nickname,playing_game_id,playing_game_title,playing_since,presence_updated_at&user_id=eq.{}",
            user_id
        );
        let (status, text) = self.rest_get(&path, token)?;
        if !is_success(status) {
            return Err(rest_error(status, &text));
        }
        let rows: Vec<RemoteRow> = serde_json::from_str(&text)
            .map_err(|error| format!("Respuesta remota no válida: {error}"))?;
        let Some(row) = rows.into_iter().next() else {
            *self.inner.presence.lock().unwrap() = None;
            return Ok(None);
        };
        let playing = row.playing();
        *self.inner.presence.lock().unwrap() = playing;
        self.apply_remote_profile(user_id, row.username.as_deref(), row.nickname.as_deref());
        Ok(row.payload)
    }

    fn apply_remote_profile(&self, user_id: &str, username: Option<&str>, nickname: Option<&str>) {
        let updated = {
            let mut guard = self.inner.session.lock().unwrap();
            let Some(session) = guard.as_mut() else {
                return;
            };
            if session.user.id != user_id {
                return;
            }
            let mut changed = false;
            if let Some(value) = username.map(str::trim).filter(|value| !value.is_empty()) {
                if session.user.username.trim().is_empty() {
                    session.user.username = value.to_string();
                    changed = true;
                }
            }
            if let Some(value) = nickname.map(str::trim).filter(|value| !value.is_empty()) {
                if session.user.nickname.trim().is_empty() {
                    session.user.nickname = value.to_string();
                    session.user.display_name = value.to_string();
                    changed = true;
                }
            }
            changed.then(|| session.clone())
        };
        if let Some(session) = updated {
            let _ = write_session(&self.inner.session_path, &session);
        }
    }

    /// La salida ordenada deja la presencia limpia aunque un pulso en vuelo
    /// intente escribir después; la base también limpia estados huérfanos.
    pub fn close_presence(&self) -> Result<(), String> {
        self.inner.presence_closed.store(true, Ordering::SeqCst);
        self.set_presence(None)
    }

    pub fn set_presence(&self, playing: Option<CloudPlaying>) -> Result<(), String> {
        let _guard = self.inner.presence_io.lock().unwrap();
        let playing = if self.inner.presence_closed.load(Ordering::SeqCst) {
            None
        } else {
            playing
        };
        self.ensure_configured()?;
        let token = self.access_token()?;
        let user_id = self
            .user()
            .map(|user| user.id)
            .ok_or_else(|| "Inicia sesión para sincronizar".to_string())?;
        let body = if let Some(playing) = &playing {
            json!({
                "user_id": user_id,
                "playing_game_id": playing.id,
                "playing_game_title": playing.title,
                "playing_since": playing.since,
                "presence_updated_at": playing.updated_at,
            })
        } else {
            json!({
                "user_id": user_id,
                "playing_game_id": Value::Null,
                "playing_game_title": Value::Null,
                "playing_since": Value::Null,
                "presence_updated_at": unix_millis(),
            })
        };
        let path = format!("/rest/v1/{SYNC_TABLE}?on_conflict=user_id");
        let (status, text) = self.rest_post(&path, &token, &body)?;
        if !is_success(status) {
            return Err(rest_error(status, &text));
        }
        *self.inner.presence.lock().unwrap() = playing;
        Ok(())
    }

    pub fn push(
        &self,
        token: &str,
        user_id: &str,
        snapshot: &CloudSnapshot,
    ) -> Result<(), String> {
        let path = format!("/rest/v1/{SYNC_TABLE}?on_conflict=user_id");
        let user = self.user();
        let username = user
            .as_ref()
            .map(|user| user.username.trim())
            .filter(|value| !value.is_empty());
        let nickname = user
            .as_ref()
            .map(|user| user.nickname.trim())
            .filter(|value| !value.is_empty());
        let body = json!({
            "user_id": user_id,
            "username": username,
            "nickname": nickname,
            "payload": snapshot,
            "updated_at": unix_millis(),
        });
        let (status, text) = self.rest_post(&path, token, &body)?;
        if !is_success(status) {
            return Err(rest_error(status, &text));
        }
        Ok(())
    }

    fn ensure_configured(&self) -> Result<(), String> {
        if self.configured() {
            Ok(())
        } else {
            Err("Faltan SUPABASE_URL o PUBLISHABLE_KEY en .env".to_string())
        }
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}{}", self.inner.url, path)
    }

    fn store_session(&self, session: Session) -> Result<(), String> {
        write_session(&self.inner.session_path, &session)?;
        let mut current = self.inner.session.lock().unwrap();
        if current
            .as_ref()
            .map(|previous| previous.user.id != session.user.id)
            .unwrap_or(false)
        {
            *self.inner.presence.lock().unwrap() = None;
        }
        *current = Some(session);
        Ok(())
    }

    fn auth_post(&self, path: &str, body: &Value) -> Result<(u16, String), String> {
        let request = self
            .inner
            .client
            .post(self.endpoint(path))
            .header("apikey", self.inner.key.as_str())
            .header(ACCEPT, "application/json")
            .json(body);
        send(request)
    }

    fn auth_post_with_token(
        &self,
        path: &str,
        token: &str,
        body: &Value,
    ) -> Result<(u16, String), String> {
        let request = self
            .inner
            .client
            .post(self.endpoint(path))
            .header("apikey", self.inner.key.as_str())
            .header(ACCEPT, "application/json")
            .bearer_auth(token)
            .json(body);
        send(request)
    }

    fn fetch_user(&self, token: &str) -> Result<RawUser, String> {
        let (status, text) = self.auth_get_with_token("/auth/v1/user", token)?;
        if !is_success(status) {
            return Err(api_error(status, &text));
        }
        serde_json::from_str(&text)
            .map_err(|error| format!("Usuario no válido en la respuesta: {error}"))
    }

    fn auth_get_with_token(&self, path: &str, token: &str) -> Result<(u16, String), String> {
        let request = self
            .inner
            .client
            .get(self.endpoint(path))
            .header("apikey", self.inner.key.as_str())
            .header(ACCEPT, "application/json")
            .bearer_auth(token);
        send(request)
    }

    fn rest_get(&self, path: &str, token: &str) -> Result<(u16, String), String> {
        let request = self
            .inner
            .client
            .get(self.endpoint(path))
            .header("apikey", self.inner.key.as_str())
            .header(ACCEPT, "application/json")
            .bearer_auth(token);
        send(request)
    }

    fn rest_post(
        &self,
        path: &str,
        token: &str,
        body: &Value,
    ) -> Result<(u16, String), String> {
        let request = self
            .inner
            .client
            .post(self.endpoint(path))
            .header("apikey", self.inner.key.as_str())
            .header(ACCEPT, "application/json")
            .header("Prefer", "resolution=merge-duplicates,return=minimal")
            .bearer_auth(token)
            .json(body);
        send(request)
    }
}

impl Default for Cloud {
    fn default() -> Self {
        Self::new()
    }
}

fn validate_email(email: &str) -> Result<&str, String> {
    let email = email.trim();
    let valid = email
        .split_once('@')
        .map(|(user, domain)| !user.is_empty() && domain.contains('.') && !domain.starts_with('.'))
        .unwrap_or(false);
    if !valid {
        return Err("Introduce un correo válido".to_string());
    }
    Ok(email)
}

fn validate_new_password(password: &str) -> Result<(), String> {
    let length_ok = password.chars().count() >= 8;
    let has_letter = password.chars().any(|ch| ch.is_alphabetic());
    let has_digit = password.chars().any(|ch| ch.is_ascii_digit());
    if !length_ok || !has_letter || !has_digit {
        return Err(
            "La contraseña debe tener al menos 8 caracteres, con letras y números".to_string(),
        );
    }
    Ok(())
}

fn validate_username(username: &str) -> Result<String, String> {
    let username = username.trim();
    let length = username.chars().count();
    let valid = (3..=24).contains(&length)
        && username
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
    if !valid {
        return Err(
            "El nombre de usuario debe tener entre 3 y 24 caracteres y usar solo letras, números o guiones bajos"
                .to_string(),
        );
    }
    Ok(username.to_string())
}

fn validate_nickname(nickname: &str) -> Result<String, String> {
    let nickname = nickname.trim();
    let length = nickname.chars().count();
    if !(2..=40).contains(&length) || nickname.chars().any(char::is_control) {
        return Err("El apodo debe tener entre 2 y 40 caracteres".to_string());
    }
    Ok(nickname.to_string())
}

fn generate_pkce() -> (String, String) {
    let mut bytes = [0u8; 64];
    rand::rng().fill_bytes(&mut bytes);
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

fn parse_auth_callback(raw_url: &str) -> Result<HashMap<String, String>, String> {
    let url = Url::parse(raw_url.trim())
        .map_err(|_| "El enlace de verificación no es válido".to_string())?;
    if url.scheme() != "auera"
        || url.host_str() != Some("auth")
        || url.path().trim_end_matches('/') != "/callback"
    {
        return Err("El enlace no pertenece a Auera".to_string());
    }
    let mut params = HashMap::new();
    for (key, value) in url.query_pairs() {
        params.insert(key.into_owned(), value.into_owned());
    }
    if let Some(fragment) = url.fragment() {
        for (key, value) in url::form_urlencoded::parse(fragment.as_bytes()) {
            params.insert(key.into_owned(), value.into_owned());
        }
    }
    Ok(params)
}

fn load_pending(path: &PathBuf) -> Result<PendingAuth, String> {
    let raw = fs::read_to_string(path).map_err(|_| "No hay una verificación pendiente en este equipo".to_string())?;
    serde_json::from_str(&raw).map_err(|_| "La verificación pendiente no es válida".to_string())
}

fn write_private_json<T: Serialize>(path: &PathBuf, value: &T) -> Result<(), String> {
    let raw = serde_json::to_string_pretty(value).map_err(|error| error.to_string())?;
    write_private(path, &raw)
}

#[cfg(unix)]
fn write_private(path: &PathBuf, contents: &str) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(|error| error.to_string())?;
    file.write_all(contents.as_bytes()).map_err(|error| error.to_string())
}

#[cfg(not(unix))]
fn write_private(path: &PathBuf, contents: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    fs::write(path, contents).map_err(|error| error.to_string())
}

fn send(request: RequestBuilder) -> Result<(u16, String), String> {
    let response = request
        .send()
        .map_err(|error| format!("No se pudo conectar con Supabase: {error}"))?;
    let status = response.status().as_u16();
    let text = response
        .text()
        .map_err(|error| format!("No se pudo leer la respuesta de Supabase: {error}"))?;
    Ok((status, text))
}

fn is_success(status: u16) -> bool {
    (200..300).contains(&status)
}

fn parse_json(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|error| format!("Respuesta no válida de Supabase: {error}"))
}

fn api_error(status: u16, text: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        for key in ["msg", "message", "error_description", "error"] {
            if let Some(message) = value.get(key).and_then(Value::as_str) {
                if !message.trim().is_empty() {
                    return translate_error(message.trim(), status);
                }
            }
        }
        if let Some(items) = value.get("errors").and_then(Value::as_array) {
            let messages: Vec<&str> = items
                .iter()
                .filter_map(|item| item.get("message").and_then(Value::as_str))
                .collect();
            if !messages.is_empty() {
                return messages.join(" · ");
            }
        }
    }
    let text = text.trim();
    if text.is_empty() {
        format!("Supabase respondió con error {status}")
    } else {
        translate_error(text, status)
    }
}

fn translate_error(message: &str, status: u16) -> String {
    let lower = message.to_lowercase();
    if lower.contains("invalid login credentials") {
        return "Correo o contraseña incorrectos".to_string();
    }
    if lower.contains("user already registered") || lower.contains("already been registered") {
        return "Ya existe una cuenta con ese correo".to_string();
    }
    if lower.contains("email not confirmed") {
        return "Confirma tu correo antes de iniciar sesión".to_string();
    }
    if lower.contains("password")
        && (lower.contains("letters")
            || lower.contains("digits")
            || lower.contains("numbers")
            || lower.contains("requirements"))
    {
        return "La contraseña debe tener al menos 8 caracteres, con letras y números".to_string();
    }
    if lower.contains("password") && lower.contains("least") {
        return "La contraseña debe tener al menos 8 caracteres, con letras y números".to_string();
    }
    if lower.contains("expired") || lower.contains("flow_state_expired") {
        return "El enlace ha caducado. Vuelve a registrarte o solicita un correo nuevo.".to_string();
    }
    if lower.contains("flow_state_not_found") || lower.contains("invalid or has expired") {
        return "El enlace ya se usó o no es válido. Vuelve a registrarte o inicia sesión.".to_string();
    }
    if status == 429 {
        return "Demasiados intentos. Espera un momento y vuelve a probar.".to_string();
    }
    message.to_string()
}

fn rest_error(status: u16, text: &str) -> String {
    let lower = text.to_lowercase();
    if (lower.contains("duplicate key") || lower.contains("23505"))
        && lower.contains("username")
    {
        return "Ese nombre de usuario ya está en uso".to_string();
    }
    if lower.contains("pgrst204")
        || lower.contains("42703")
        || (lower.contains("column") && lower.contains("does not exist"))
    {
        return format!(
            "Falta actualizar la tabla {SYNC_TABLE} en Supabase. Vuelve a ejecutar supabase/schema.sql."
        );
    }
    if text.contains(SYNC_TABLE)
        || text.contains("PGRST205")
        || text.contains("42P01")
        || status == 404
    {
        return format!(
            "Falta la tabla {SYNC_TABLE} o sus permisos en Supabase. Ejecuta supabase/schema.sql."
        );
    }
    api_error(status, text)
}

fn session_from_value(value: &Value, previous_refresh: Option<&str>) -> Result<Session, String> {
    let access_token = value
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or_else(|| "Supabase no devolvió una sesión".to_string())?
        .to_string();
    let refresh_token = value
        .get("refresh_token")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| previous_refresh.map(str::to_string))
        .ok_or_else(|| "Supabase no devolvió un token de renovación".to_string())?;
    let expires_at = value
        .get("expires_at")
        .and_then(Value::as_i64)
        .or_else(|| {
            value
                .get("expires_in")
                .and_then(Value::as_i64)
                .map(|seconds| unix_now() + seconds)
        })
        .unwrap_or_else(|| unix_now() + 3600);
    let user_value = value.get("user").cloned().unwrap_or_else(|| value.clone());
    let raw_user: RawUser = serde_json::from_value(user_value)
        .map_err(|error| format!("Usuario no válido en la respuesta: {error}"))?;
    Ok(Session {
        access_token,
        refresh_token,
        expires_at,
        user: user_from_raw(raw_user),
        last_sync_at: None,
    })
}

fn user_from_raw(raw: RawUser) -> CloudUser {
    let email = raw.email.unwrap_or_default();
    let metadata = raw.user_metadata.unwrap_or(Value::Null);
    let meta_string = |keys: &[&str]| -> Option<String> {
        keys.iter()
            .find_map(|key| metadata.get(key).and_then(Value::as_str))
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let username = meta_string(&["username"])
        .unwrap_or_else(|| email.split('@').next().unwrap_or("Jugador").to_string());
    let nickname = meta_string(&["nickname", "display_name", "full_name", "name"])
        .unwrap_or_else(|| username.clone());
    let avatar_url = meta_string(&["avatar_url", "picture"]);
    CloudUser {
        id: raw.id,
        email,
        username,
        nickname: nickname.clone(),
        display_name: nickname,
        avatar_url,
        created_at: raw.created_at,
    }
}

fn write_session(path: &PathBuf, session: &Session) -> Result<(), String> {
    write_private_json(path, session)
}

/// Fusión no destructiva: conserva la unión de biblioteca y carpetas y
/// resuelve los campos de progreso con reglas monotónicas o de última fecha.
pub fn merge_snapshots(local: &CloudSnapshot, remote: &CloudSnapshot) -> CloudSnapshot {
    let mut deleted = local.deleted_games.clone();
    for (id, deleted_at) in &remote.deleted_games {
        let entry = deleted.entry(id.clone()).or_insert(0);
        *entry = (*entry).max(*deleted_at);
    }

    let mut games = Vec::new();
    let mut aliases: HashMap<String, String> = HashMap::new();
    let mut groups: HashMap<String, Vec<String>> = HashMap::new();
    for game in &local.games {
        add_snapshot_game(&mut games, &mut aliases, &mut groups, game.clone());
    }
    for game in &remote.games {
        add_snapshot_game(&mut games, &mut aliases, &mut groups, game.clone());
    }

    let mut kept = Vec::with_capacity(games.len());
    for game in games {
        let ids = groups
            .get(&game.id)
            .cloned()
            .unwrap_or_else(|| vec![game.id.clone()]);
        let latest_deleted = ids
            .iter()
            .filter_map(|id| deleted.get(id).copied())
            .max();
        if let Some(deleted_at) = latest_deleted.filter(|at| *at > game.sync_updated_at) {
            let entry = deleted.entry(game.id.clone()).or_insert(0);
            *entry = (*entry).max(deleted_at);
            continue;
        }
        for id in &ids {
            if deleted
                .get(id)
                .map(|deleted_at| game.sync_updated_at >= *deleted_at)
                .unwrap_or(false)
            {
                deleted.remove(id);
            }
        }
        kept.push(game);
    }
    let mut games = kept;
    games.sort_by_key(|game| game.title.to_lowercase());

    let mut folders = local.folders.clone();
    for remote_folder in &remote.folders {
        if let Some(local_folder) = folders.iter_mut().find(|folder| folder.id == remote_folder.id) {
            *local_folder = merge_folder(local_folder, remote_folder);
        } else {
            folders.push(remote_folder.clone());
        }
    }
    for folder in &mut folders {
        remap_game_ids(&mut folder.games, &aliases);
    }
    folders.sort_by_key(|folder| folder.name.to_lowercase());

    let mut prefs = if remote.prefs.sync_updated_at > local.prefs.sync_updated_at {
        remote.prefs.clone()
    } else {
        local.prefs.clone()
    };
    remap_game_ids(&mut prefs.library_order, &aliases);
    remap_game_ids(&mut prefs.rail_order, &aliases);

    let remote_settings_win = remote.minecraft_updated_at > local.minecraft_updated_at
        || (remote.minecraft_updated_at == local.minecraft_updated_at
            && local.minecraft_enabled.is_none()
            && remote.minecraft_enabled.is_some());
    let (minecraft_enabled, minecraft_updated_at) = if remote_settings_win {
        (remote.minecraft_enabled, remote.minecraft_updated_at)
    } else {
        (local.minecraft_enabled, local.minecraft_updated_at)
    };

    CloudSnapshot {
        version: SYNC_VERSION,
        games,
        folders,
        prefs,
        deleted_games: deleted,
        minecraft_enabled,
        minecraft_updated_at,
    }
}

fn remap_game_ids(ids: &mut Vec<String>, aliases: &HashMap<String, String>) {
    let mut seen = HashSet::new();
    let remapped: Vec<String> = ids
        .iter()
        .filter_map(|id| {
            let mapped = aliases.get(id).cloned().unwrap_or_else(|| id.clone());
            seen.insert(mapped.clone()).then_some(mapped)
        })
        .collect();
    *ids = remapped;
}

fn canonical_rank(game: &Game) -> (u8, &str) {
    let priority = if game.id.starts_with("folder:") {
        2
    } else if game.id.starts_with("manual:") {
        1
    } else {
        0
    };
    (priority, game.id.as_str())
}

fn merge_identity_game(existing: &Game, incoming: &Game) -> Game {
    if existing.id == incoming.id {
        return merge_game(existing, incoming);
    }
    let winner = if canonical_rank(incoming) < canonical_rank(existing) {
        incoming
    } else {
        existing
    };
    let mut merged = merge_game(existing, incoming);
    merged.id = winner.id.clone();
    merged.source = winner.source;
    if winner.app_id.is_some() {
        merged.app_id = winner.app_id;
    } else if merged.app_id.is_none() {
        merged.app_id = existing.app_id.or(incoming.app_id);
    }
    if merged.emulator.is_none() {
        merged.emulator = winner.emulator.or(incoming.emulator).or(existing.emulator);
    }
    if merged.console.is_none() {
        merged.console = winner
            .console
            .clone()
            .or_else(|| incoming.console.clone())
            .or_else(|| existing.console.clone());
    }
    if winner.platform_locked {
        merged.platform = winner.platform;
        merged.platform_locked = true;
    }
    if !existing.custom_title && !incoming.custom_title {
        merged.title = winner.title.clone();
    } else if existing.custom_title
        && incoming.custom_title
        && existing.sync_updated_at == incoming.sync_updated_at
    {
        merged.title = winner.title.clone();
    }
    if merged.executable.is_none() {
        merged.executable = incoming
            .executable
            .clone()
            .or_else(|| existing.executable.clone());
    }
    if merged.install_dir.as_os_str().is_empty() {
        merged.install_dir = if incoming.install_dir.as_os_str().is_empty() {
            existing.install_dir.clone()
        } else {
            incoming.install_dir.clone()
        };
    }
    if merged.prefix.is_none() {
        merged.prefix = incoming
            .prefix
            .clone()
            .or_else(|| existing.prefix.clone());
        if merged.proton.is_none() {
            merged.proton = incoming.proton.clone().or_else(|| existing.proton.clone());
        }
    }
    if merged.size_bytes.is_none() {
        merged.size_bytes = existing.size_bytes.or(incoming.size_bytes);
    }
    if merged.sgdb_id.is_none() {
        merged.sgdb_id = existing.sgdb_id.or(incoming.sgdb_id);
    }
    if merged.rawg_id.is_none() {
        merged.rawg_id = existing.rawg_id.or(incoming.rawg_id);
    }
    merged
}

fn is_manual_art_path(path: &std::path::Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.contains("-manual-"))
        .unwrap_or(false)
}

fn clear_manual_art_urls(art: &mut crate::model::Art) {
    if art.cover.as_deref().map(is_manual_art_path).unwrap_or(false) {
        art.urls.cover = None;
    }
    if art.hero.as_deref().map(is_manual_art_path).unwrap_or(false) {
        art.urls.hero = None;
    }
    if art.logo.as_deref().map(is_manual_art_path).unwrap_or(false) {
        art.urls.logo = None;
    }
    if art.icon.as_deref().map(is_manual_art_path).unwrap_or(false) {
        art.urls.icon = None;
    }
    if art
        .background
        .as_deref()
        .map(is_manual_art_path)
        .unwrap_or(false)
    {
        art.urls.background = None;
    }
}

fn add_snapshot_game(
    games: &mut Vec<Game>,
    aliases: &mut HashMap<String, String>,
    groups: &mut HashMap<String, Vec<String>>,
    mut incoming: Game,
) {
    clear_manual_art_urls(&mut incoming.art);
    incoming.art.prune_missing();
    let found = games
        .iter()
        .position(|game| game.id == incoming.id)
        .or_else(|| {
            aliases.get(&incoming.id).and_then(|canonical| {
                games.iter().position(|game| &game.id == canonical)
            })
        })
        .or_else(|| {
            games
                .iter()
                .position(|game| same_game_identity(game, &incoming))
        });
    match found {
        Some(index) => {
            let existing = games[index].clone();
            let old_id = existing.id.clone();
            let incoming_id = incoming.id.clone();
            let merged = merge_identity_game(&existing, &incoming);
            let new_id = merged.id.clone();
            if new_id != old_id {
                for value in aliases.values_mut() {
                    if *value == old_id {
                        *value = new_id.clone();
                    }
                }
            }
            aliases.insert(old_id.clone(), new_id.clone());
            aliases.insert(incoming_id.clone(), new_id.clone());
            aliases.insert(new_id.clone(), new_id.clone());
            let mut ids = groups.remove(&old_id).unwrap_or_default();
            if !ids.iter().any(|id| id == &old_id) {
                ids.push(old_id);
            }
            if !ids.iter().any(|id| id == &incoming_id) {
                ids.push(incoming_id);
            }
            if !ids.iter().any(|id| id == &new_id) {
                ids.push(new_id.clone());
            }
            groups.insert(new_id, ids);
            games[index] = merged;
        }
        None => {
            let id = incoming.id.clone();
            aliases.insert(id.clone(), id.clone());
            groups.insert(id.clone(), vec![id]);
            games.push(incoming);
        }
    }
}

fn merge_game(local: &Game, remote: &Game) -> Game {
    let mut merged = local.clone();
    if remote.custom_title
        && (!local.custom_title || remote.sync_updated_at > local.sync_updated_at)
    {
        merged.title = remote.title.clone();
    }
    merged.custom_title = local.custom_title || remote.custom_title;
    merged.playtime_min = local.playtime_min.max(remote.playtime_min);
    merged.last_played = match (local.last_played, remote.last_played) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    if remote.last_played.unwrap_or(0) > local.last_played.unwrap_or(0) {
        merged.last_session_min = remote.last_session_min;
    } else if local.last_played.unwrap_or(0) > remote.last_played.unwrap_or(0) {
        merged.last_session_min = local.last_session_min;
    } else {
        merged.last_session_min = local.last_session_min.max(remote.last_session_min);
    }
    if remote.favorite_updated_at > local.favorite_updated_at {
        merged.favorite = remote.favorite;
    } else if remote.favorite_updated_at == local.favorite_updated_at {
        merged.favorite = local.favorite || remote.favorite;
    } else {
        merged.favorite = local.favorite;
    }
    merged.favorite_updated_at = local
        .favorite_updated_at
        .max(remote.favorite_updated_at);
    // El acento es un dato derivado del arte: si local no lo tiene, se adopta
    // el de la nube para no recalcularlo en cada equipo.
    if merged.accent.is_none() {
        merged.accent = remote.accent.clone();
    }
    // El arte puede venir de otro equipo con rutas distintas. Solo se acepta
    // una ruta si el archivo existe en este equipo; las URLs de origen se
    // completan siempre para poder volver a descargar lo que falte. Una imagen
    // elegida a mano no tiene URL y manda sobre una URL antigua de la nube.
    let is_manual = |path: &Option<std::path::PathBuf>| {
        path.as_deref().map(is_manual_art_path).unwrap_or(false)
    };
    let merge_slot = |local_path: &Option<std::path::PathBuf>,
                      local_url: &Option<String>,
                      remote_path: &Option<std::path::PathBuf>,
                      remote_url: &Option<String>|
     -> (Option<std::path::PathBuf>, Option<String>) {
        let local_manual = is_manual(local_path);
        let remote_manual = is_manual(remote_path);
        let local_has_path = local_path.as_ref().filter(|path| path.is_file());
        let path = local_has_path.cloned().or_else(|| {
            remote_path
                .as_ref()
                .filter(|path| path.is_file())
                .cloned()
        });
        let url = if local_manual || (local_has_path.is_none() && remote_manual) {
            None
        } else if local_path.is_some() {
            local_url.clone()
        } else {
            local_url.clone().or_else(|| remote_url.clone())
        };
        (path, url)
    };
    let (hero, hero_url) = merge_slot(
        &local.art.hero,
        &local.art.urls.hero,
        &remote.art.hero,
        &remote.art.urls.hero,
    );
    let (cover, cover_url) = merge_slot(
        &local.art.cover,
        &local.art.urls.cover,
        &remote.art.cover,
        &remote.art.urls.cover,
    );
    let (logo, logo_url) = merge_slot(
        &local.art.logo,
        &local.art.urls.logo,
        &remote.art.logo,
        &remote.art.urls.logo,
    );
    let (icon, icon_url) = merge_slot(
        &local.art.icon,
        &local.art.urls.icon,
        &remote.art.icon,
        &remote.art.urls.icon,
    );
    let (background, background_url) = merge_slot(
        &local.art.background,
        &local.art.urls.background,
        &remote.art.background,
        &remote.art.urls.background,
    );
    merged.art.hero = hero;
    merged.art.cover = cover;
    merged.art.logo = logo;
    merged.art.icon = icon;
    merged.art.background = background;
    merged.art.urls.hero = hero_url;
    merged.art.urls.cover = cover_url;
    merged.art.urls.logo = logo_url;
    merged.art.urls.icon = icon_url;
    merged.art.urls.background = background_url;
    merged.art_rev = local.art_rev.max(remote.art_rev);
    merged.sync_updated_at = local
        .sync_updated_at
        .max(remote.sync_updated_at);
    merged
}

fn merge_folder(local: &Folder, remote: &Folder) -> Folder {
    let (newer, older) = if remote.sync_updated_at > local.sync_updated_at {
        (remote, local)
    } else {
        (local, remote)
    };
    let mut games = newer.games.clone();
    for game in &older.games {
        if !games.contains(game) {
            games.push(game.clone());
        }
    }
    Folder {
        id: local.id.clone(),
        name: newer.name.clone(),
        games,
        sync_updated_at: local
            .sync_updated_at
            .max(remote.sync_updated_at),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Game, Platform, Source};
    use std::path::PathBuf;

    fn game(id: &str, title: &str, favorite: bool, favorite_at: i64) -> Game {
        let mut game = Game::new(
            id.to_string(),
            title.to_string(),
            Source::Steam,
            PathBuf::from("/games").join(id),
        );
        game.platform = Platform::Linux;
        game.favorite = favorite;
        game.favorite_updated_at = favorite_at;
        game
    }

    #[test]
    fn valida_usuario_y_apodo() {
        assert_eq!(validate_username(" fran_99 ").unwrap(), "fran_99");
        assert!(validate_username("ab").is_err());
        assert!(validate_username("con espacio").is_err());
        assert!(validate_username("ábc").is_err());
        assert_eq!(validate_nickname("  Fran  ").unwrap(), "Fran");
        assert!(validate_nickname("a").is_err());
        assert!(validate_nickname("Fran\nGM").is_err());
    }

    #[test]
    fn lee_usuario_y_apodo_desde_los_metadatos() {
        let raw = RawUser {
            id: "id".to_string(),
            email: Some("fran@example.com".to_string()),
            created_at: None,
            user_metadata: Some(json!({
                "username": "fran_99",
                "nickname": "Fran",
            })),
        };
        let user = user_from_raw(raw);
        assert_eq!(user.username, "fran_99");
        assert_eq!(user.nickname, "Fran");
        assert_eq!(user.display_name, "Fran");
    }

    #[test]
    fn valida_la_politica_de_contrasena_nueva() {
        assert!(validate_new_password("abc12345").is_ok());
        assert!(validate_new_password("Contraseña9").is_ok());
        assert!(validate_new_password("abc1234").is_err());
        assert!(validate_new_password("abcdefgh").is_err());
        assert!(validate_new_password("12345678").is_err());
    }

    #[test]
    fn extrae_parametros_de_los_enlaces_de_verificacion() {
        let code = parse_auth_callback("auera://auth/callback?code=abc").unwrap();
        assert_eq!(code.get("code").map(String::as_str), Some("abc"));

        let fragment = parse_auth_callback(
            "auera://auth/callback#access_token=tok&refresh_token=ref&expires_in=3600",
        )
        .unwrap();
        assert_eq!(fragment.get("access_token").map(String::as_str), Some("tok"));
        assert_eq!(fragment.get("refresh_token").map(String::as_str), Some("ref"));
        assert!(parse_auth_callback("https://auth/callback?code=abc").is_err());
        assert!(parse_auth_callback("auera://otro/callback?code=abc").is_err());
    }

    #[test]
    fn fusiona_biblioteca_sin_perder_juegos_y_con_horas_maximas() {
        let mut local_game = game("steam:1", "Alpha", true, 0);
        local_game.playtime_min = 120;
        local_game.last_played = Some(100);
        let mut remote_game = game("steam:1", "Alpha", false, 50);
        remote_game.playtime_min = 90;
        remote_game.last_played = Some(200);
        remote_game.last_session_min = 30;
        let remote_only = game("steam:2", "Beta", true, 10);

        let local = CloudSnapshot {
            games: vec![local_game],
            ..CloudSnapshot::default()
        };
        let remote = CloudSnapshot {
            games: vec![remote_game, remote_only],
            ..CloudSnapshot::default()
        };
        let merged = merge_snapshots(&local, &remote);

        assert_eq!(merged.games.len(), 2);
        let alpha = merged.games.iter().find(|game| game.id == "steam:1").unwrap();
        assert_eq!(alpha.playtime_min, 120);
        assert_eq!(alpha.last_played, Some(200));
        assert_eq!(alpha.last_session_min, 30);
        assert!(!alpha.favorite);
        assert_eq!(alpha.favorite_updated_at, 50);
    }

    #[test]
    fn fusiona_carpetas_y_elige_preferencias_mas_recientes() {
        let local = CloudSnapshot {
            folders: vec![Folder {
                id: "folder-1".into(),
                name: "Favoritos".into(),
                games: vec!["steam:1".into()],
                sync_updated_at: 10,
            }],
            prefs: Prefs {
                favorites_only: true,
                sync_updated_at: 10,
                ..Prefs::default()
            },
            ..CloudSnapshot::default()
        };
        let remote = CloudSnapshot {
            folders: vec![Folder {
                id: "folder-1".into(),
                name: "Favoritos".into(),
                games: vec!["steam:2".into(), "steam:1".into()],
                sync_updated_at: 30,
            }],
            prefs: Prefs {
                favorites_only: false,
                sync_updated_at: 30,
                ..Prefs::default()
            },
            ..CloudSnapshot::default()
        };
        let merged = merge_snapshots(&local, &remote);
        assert_eq!(merged.folders[0].games, ["steam:2", "steam:1"]);
        assert!(!merged.prefs.favorites_only);
        assert_eq!(merged.prefs.sync_updated_at, 30);
    }

    #[test]
    fn conserva_orden_manual_y_acento_al_fusionar() {
        let local_cover = std::env::temp_dir().join(format!(
            "auera-cover-{}-{}.png",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&local_cover, b"cover").unwrap();
        let mut local_game = game("steam:1", "Alpha", false, 0);
        local_game.accent = None;
        local_game.art.cover = Some(local_cover.clone());
        local_game.art.urls.cover = None;
        let mut remote_game = game("steam:1", "Alpha", false, 0);
        remote_game.accent = Some("#c49cff".into());
        remote_game.art.urls.hero = Some("https://cdn.example/hero.jpg".into());
        remote_game.art.urls.cover = Some("https://cdn.example/cover.png".into());

        let local = CloudSnapshot {
            games: vec![local_game],
            prefs: Prefs {
                sort: crate::prefs::Sort::Manual,
                library_order: vec!["steam:1".into(), "steam:2".into()],
                sync_updated_at: 40,
                ..Prefs::default()
            },
            ..CloudSnapshot::default()
        };
        let remote = CloudSnapshot {
            games: vec![remote_game],
            prefs: Prefs {
                sort: crate::prefs::Sort::Name,
                library_order: vec!["steam:2".into(), "steam:1".into()],
                sync_updated_at: 20,
                ..Prefs::default()
            },
            ..CloudSnapshot::default()
        };
        let merged = merge_snapshots(&local, &remote);
        assert_eq!(merged.prefs.sort, crate::prefs::Sort::Manual);
        assert_eq!(merged.prefs.library_order, ["steam:1", "steam:2"]);
        assert_eq!(merged.games[0].accent.as_deref(), Some("#c49cff"));
        assert_eq!(
            merged.games[0].art.cover.as_deref(),
            Some(local_cover.as_path())
        );
        assert_eq!(merged.games[0].art.urls.cover, None);
        assert_eq!(
            merged.games[0].art.urls.hero.as_deref(),
            Some("https://cdn.example/hero.jpg")
        );
        let _ = std::fs::remove_file(local_cover);
    }

    #[test]
    fn el_arte_manual_no_propaga_url_a_otro_equipo() {
        let manual_cover = std::env::temp_dir().join(format!(
            "cover-manual-{:08x}.png",
            std::process::id()
        ));
        std::fs::write(&manual_cover, b"manual").unwrap();

        let mut local_game = game("steam:1", "Alpha", false, 0);
        local_game.art.cover = Some(manual_cover.clone());
        local_game.art.urls.cover = None;
        let mut remote_game = game("steam:1", "Alpha", false, 0);
        remote_game.art.cover = Some(manual_cover.clone());
        remote_game.art.urls.cover = Some("https://cdn.example/vieja.png".into());
        let merged = merge_snapshots(
            &CloudSnapshot {
                games: vec![local_game],
                ..CloudSnapshot::default()
            },
            &CloudSnapshot {
                games: vec![remote_game],
                ..CloudSnapshot::default()
            },
        );
        assert_eq!(
            merged.games[0].art.cover.as_deref(),
            Some(manual_cover.as_path())
        );
        assert_eq!(merged.games[0].art.urls.cover, None);

        let mut remote_manual = game("steam:2", "Beta", false, 0);
        remote_manual.art.cover = Some(PathBuf::from(
            "/art/otro-equipo/cover-manual-deadbeef.png",
        ));
        remote_manual.art.urls.cover = Some("https://cdn.example/vieja.png".into());
        let fresh = merge_snapshots(
            &CloudSnapshot::default(),
            &CloudSnapshot {
                games: vec![remote_manual],
                ..CloudSnapshot::default()
            },
        );
        assert!(fresh.games[0].art.cover.is_none());
        assert_eq!(fresh.games[0].art.urls.cover, None);
        let _ = std::fs::remove_file(manual_cover);
    }

    #[test]
    fn descarta_rutas_de_arte_remotas_que_no_existen_en_este_equipo() {
        let mut remote_game = game("steam:1", "Alpha", false, 0);
        remote_game.art.cover = Some(PathBuf::from("/art/otro-equipo/cover.png"));
        remote_game.art.background = Some(PathBuf::from("/art/otro-equipo/fondo.jpg"));
        remote_game.art.urls.cover = Some("https://cdn.example/cover.png".into());
        remote_game.art.urls.background = Some("https://cdn.example/fondo.jpg".into());

        let merged = merge_snapshots(
            &CloudSnapshot {
                games: vec![game("steam:1", "Alpha", false, 0)],
                ..CloudSnapshot::default()
            },
            &CloudSnapshot {
                games: vec![remote_game],
                ..CloudSnapshot::default()
            },
        );

        assert!(merged.games[0].art.cover.is_none());
        assert!(merged.games[0].art.background.is_none());
        assert_eq!(
            merged.games[0].art.urls.cover.as_deref(),
            Some("https://cdn.example/cover.png")
        );
        assert_eq!(
            merged.games[0].art.urls.background.as_deref(),
            Some("https://cdn.example/fondo.jpg")
        );
    }

    #[test]
    fn sincroniza_minecraft_por_la_marca_mas_reciente() {
        let local = CloudSnapshot {
            minecraft_enabled: Some(false),
            minecraft_updated_at: 100,
            ..CloudSnapshot::default()
        };
        let remote = CloudSnapshot {
            minecraft_enabled: Some(true),
            minecraft_updated_at: 200,
            ..CloudSnapshot::default()
        };
        let merged = merge_snapshots(&local, &remote);
        assert_eq!(merged.minecraft_enabled, Some(true));
        assert_eq!(merged.minecraft_updated_at, 200);

        let merged = merge_snapshots(&remote, &local);
        assert_eq!(merged.minecraft_enabled, Some(true));
        assert_eq!(merged.minecraft_updated_at, 200);

        let local_newer = CloudSnapshot {
            minecraft_enabled: Some(false),
            minecraft_updated_at: 300,
            ..CloudSnapshot::default()
        };
        let merged = merge_snapshots(&local_newer, &remote);
        assert_eq!(merged.minecraft_enabled, Some(false));
        assert_eq!(merged.minecraft_updated_at, 300);
    }
    #[test]
    fn un_borrado_local_no_se_resucita_con_el_remoto() {
        let mut local_game = game("steam:1", "Alpha", false, 0);
        local_game.sync_updated_at = 500;
        let mut remote_game = game("steam:1", "Alpha", false, 0);
        remote_game.sync_updated_at = 500;
        let mut local = CloudSnapshot {
            games: vec![local_game],
            ..CloudSnapshot::default()
        };
        local.deleted_games.insert("steam:1".into(), 600);
        let remote = CloudSnapshot {
            games: vec![remote_game],
            ..CloudSnapshot::default()
        };
        let merged = merge_snapshots(&local, &remote);
        assert!(merged.games.is_empty());
        assert_eq!(merged.deleted_games.get("steam:1"), Some(&600));
    }

    #[test]
    fn un_juego_nuevo_posterior_al_borrado_se_conserva() {
        let mut local = CloudSnapshot::default();
        local.deleted_games.insert("steam:1".into(), 100);
        let mut remote_game = game("steam:1", "Alpha", false, 0);
        remote_game.sync_updated_at = 200;
        let remote = CloudSnapshot {
            games: vec![remote_game],
            ..CloudSnapshot::default()
        };
        let merged = merge_snapshots(&local, &remote);
        assert_eq!(merged.games.len(), 1);
        assert!(!merged.deleted_games.contains_key("steam:1"));
    }

    #[test]
    fn propaga_el_borrado_remoto_y_elimina_el_juego_local_antiguo() {
        let mut local_game = game("steam:1", "Alpha", false, 0);
        local_game.sync_updated_at = 50;
        let local = CloudSnapshot {
            games: vec![local_game],
            ..CloudSnapshot::default()
        };
        let mut remote = CloudSnapshot::default();
        remote.deleted_games.insert("steam:1".into(), 100);
        let merged = merge_snapshots(&local, &remote);
        assert!(merged.games.is_empty());
        assert_eq!(merged.deleted_games.get("steam:1"), Some(&100));
    }

    #[test]
    fn propaga_el_nombre_personalizado_mas_reciente() {
        let mut local = game("steam:1", "Nombre de tienda", false, 0);
        local.sync_updated_at = 100;
        let mut remote = game("steam:1", "Mi nombre", false, 0);
        remote.custom_title = true;
        remote.sync_updated_at = 200;
        let merged = merge_snapshots(
            &CloudSnapshot {
                games: vec![local.clone()],
                ..CloudSnapshot::default()
            },
            &CloudSnapshot {
                games: vec![remote],
                ..CloudSnapshot::default()
            },
        );
        assert_eq!(merged.games[0].title, "Mi nombre");
        assert!(merged.games[0].custom_title);

        local.custom_title = true;
        local.title = "Nombre local".into();
        local.sync_updated_at = 300;
        let mut remote = game("steam:1", "Nombre remoto", false, 0);
        remote.custom_title = true;
        remote.sync_updated_at = 200;
        let merged = merge_snapshots(
            &CloudSnapshot {
                games: vec![local],
                ..CloudSnapshot::default()
            },
            &CloudSnapshot {
                games: vec![remote],
                ..CloudSnapshot::default()
            },
        );
        assert_eq!(merged.games[0].title, "Nombre local");
    }

    #[test]
    fn lee_el_juego_en_ejecucion_de_la_fila_remota() {
        let row: RemoteRow = serde_json::from_value(json!({
            "playing_game_id": "steam:10",
            "playing_game_title": "Alpha",
            "playing_since": 1700000000,
            "presence_updated_at": 1700000123
        }))
        .unwrap();
        let playing = row.playing().unwrap();
        assert_eq!(playing.id, "steam:10");
        assert_eq!(playing.title, "Alpha");
        assert_eq!(playing.since, 1700000000);
        assert_eq!(playing.updated_at, 1700000123);

        let idle: RemoteRow = serde_json::from_value(json!({
            "playing_game_id": null,
            "presence_updated_at": 1700000123
        }))
        .unwrap();
        assert_eq!(idle.playing(), None);
    }

    #[test]
    fn fusiona_por_titulo_normalizado_aunque_cambie_el_id() {
        let mut local_game = game("folder:juego1", "Juego1", true, 50);
        local_game.playtime_min = 120;
        local_game.sync_updated_at = 100;
        let mut remote_game = game("steam:123", "Juego 1", false, 0);
        remote_game.playtime_min = 90;
        remote_game.sync_updated_at = 100;

        let local = CloudSnapshot {
            games: vec![local_game],
            folders: vec![Folder {
                id: "folder-1".into(),
                name: "Favoritos".into(),
                games: vec!["folder:juego1".into()],
                sync_updated_at: 10,
            }],
            ..CloudSnapshot::default()
        };
        let remote = CloudSnapshot {
            games: vec![remote_game],
            folders: vec![Folder {
                id: "folder-1".into(),
                name: "Favoritos".into(),
                games: vec!["steam:123".into()],
                sync_updated_at: 20,
            }],
            ..CloudSnapshot::default()
        };

        let merged = merge_snapshots(&local, &remote);
        assert_eq!(merged.games.len(), 1);
        let game = &merged.games[0];
        assert_eq!(game.id, "steam:123");
        assert_eq!(game.title, "Juego 1");
        assert_eq!(game.source, crate::model::Source::Steam);
        assert_eq!(game.playtime_min, 120);
        assert!(game.favorite);
        assert_eq!(merged.folders[0].games, ["steam:123"]);

        let reversed = merge_snapshots(&remote, &local);
        assert_eq!(reversed.games.len(), 1);
        assert_eq!(reversed.games[0].id, "steam:123");
        assert_eq!(reversed.games[0].title, "Juego 1");
        assert_eq!(reversed.games[0].playtime_min, 120);
        assert!(reversed.games[0].favorite);
        assert_eq!(reversed.folders[0].games, ["steam:123"]);
    }

    #[test]
    fn consolida_duplicados_locales_por_titulo_normalizado() {
        let mut folder_game = game("folder:juego1", "Juego1", false, 0);
        folder_game.playtime_min = 30;
        let mut steam_game = game("steam:5", "Juego 1", false, 0);
        steam_game.playtime_min = 75;
        let local = CloudSnapshot {
            games: vec![folder_game, steam_game],
            folders: vec![Folder {
                id: "folder-1".into(),
                name: "Favoritos".into(),
                games: vec!["folder:juego1".into(), "steam:5".into()],
                sync_updated_at: 10,
            }],
            prefs: Prefs {
                sort: crate::prefs::Sort::Manual,
                library_order: vec!["folder:juego1".into(), "steam:5".into()],
                sync_updated_at: 10,
                ..Prefs::default()
            },
            ..CloudSnapshot::default()
        };

        let merged = merge_snapshots(&local, &CloudSnapshot::default());
        assert_eq!(merged.games.len(), 1);
        assert_eq!(merged.games[0].id, "steam:5");
        assert_eq!(merged.games[0].playtime_min, 75);
        assert_eq!(merged.folders[0].games, ["steam:5"]);
        assert_eq!(merged.prefs.library_order, ["steam:5"]);
    }

}
