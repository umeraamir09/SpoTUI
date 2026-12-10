use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{oneshot, Mutex};

use crate::api_error::TokenError;
use crate::spotify::{
    parse_retry_after_ms, system_now_ms, AccessTokenSource, HttpTransport, Sleeper, TokioSleeper,
};

pub const LOOPBACK_HOST: &str = "127.0.0.1";
pub const LOOPBACK_PATH: &str = "/callback";
pub const REDIRECT_REGISTRATION_URI: &str = "http://127.0.0.1/callback";
const SERVICE_NAME: &str = "dev.umroo.vinylcli";
const SESSION_NAME: &str = "spotify-session-v1";
const PKCE_ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
pub const REQUIRED_SCOPES: &[&str] = &[
    "user-read-playback-state",
    "user-read-currently-playing",
    "user-modify-playback-state",
    "user-read-private",
    "user-library-read",
    "user-library-modify",
    "playlist-read-private",
    "playlist-modify-private",
    "playlist-modify-public",
];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    #[error("OAuth callback state did not match")]
    StateMismatch,
    #[error("Spotify authorization was denied")]
    Denied,
    #[error("Spotify authorization was cancelled")]
    Cancelled,
    #[error("Spotify authorization timed out")]
    Timeout,
    #[error("{0}")]
    Callback(String),
    #[error("The operating-system credential store is unavailable")]
    SecretUnavailable,
    #[error("Stored Spotify credentials are invalid")]
    SecretCorrupt,
    #[error("Spotify authorization must be renewed")]
    ReauthorizationRequired,
    #[error("{0}")]
    Message(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StoredAuthSession {
    pub account_id: String,
    pub refresh_token: String,
    pub authorized_at: String,
}

impl std::fmt::Debug for TokenGrant {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TokenGrant")
            .field("access_token", &"[redacted]")
            .field("refresh_token", &"[redacted]")
            .field("expires_in_seconds", &self.expires_in_seconds)
            .field("scope", &self.scope)
            .finish()
    }
}

#[derive(Clone)]
pub struct TokenGrant {
    pub access_token: String,
    pub expires_in_seconds: u64,
    pub refresh_token: Option<String>,
    pub scope: String,
}

pub fn generate_code_verifier(length: usize) -> Result<String, AuthError> {
    if !(43..=128).contains(&length) {
        return Err(AuthError::Message(
            "PKCE verifier length must be between 43 and 128".to_owned(),
        ));
    }
    let mut rng = rand::thread_rng();
    let verifier = (0..length)
        .map(|_| {
            let index = rng.gen_range(0..PKCE_ALPHABET.len());
            PKCE_ALPHABET[index] as char
        })
        .collect();
    Ok(verifier)
}

pub fn create_code_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

pub fn generate_oauth_state() -> String {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn validate_oauth_state(expected: &str, actual: Option<&str>) -> Result<(), AuthError> {
    let Some(actual) = actual else {
        return Err(AuthError::StateMismatch);
    };
    if actual.len() != expected.len() {
        return Err(AuthError::StateMismatch);
    }
    let mut difference = 0u32;
    for (left, right) in expected.chars().zip(actual.chars()) {
        difference |= u32::from(left) ^ u32::from(right);
    }
    if difference == 0 {
        Ok(())
    } else {
        Err(AuthError::StateMismatch)
    }
}

pub trait SecretStore: Send + Sync {
    fn get_session(&self) -> Result<Option<StoredAuthSession>, AuthError>;
    fn set_session(&self, session: &StoredAuthSession) -> Result<(), AuthError>;
    fn delete_session(&self) -> Result<(), AuthError>;
}

#[derive(Default)]
pub struct MemorySecretStore {
    session: std::sync::Mutex<Option<StoredAuthSession>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for MemorySecretStore {
    fn get_session(&self) -> Result<Option<StoredAuthSession>, AuthError> {
        Ok(self
            .session
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone())
    }

    fn set_session(&self, session: &StoredAuthSession) -> Result<(), AuthError> {
        *self
            .session
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(session.clone());
        Ok(())
    }

    fn delete_session(&self) -> Result<(), AuthError> {
        *self
            .session
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = None;
        Ok(())
    }
}

pub struct KeyringStore;

impl SecretStore for KeyringStore {
    fn get_session(&self) -> Result<Option<StoredAuthSession>, AuthError> {
        let entry = keyring::Entry::new(SERVICE_NAME, SESSION_NAME)
            .map_err(|_| AuthError::SecretUnavailable)?;
        match entry.get_password() {
            Ok(serialized) => serde_json::from_str(&serialized)
                .map(Some)
                .map_err(|_| AuthError::SecretCorrupt),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(AuthError::SecretUnavailable),
        }
    }

    fn set_session(&self, session: &StoredAuthSession) -> Result<(), AuthError> {
        let entry = keyring::Entry::new(SERVICE_NAME, SESSION_NAME)
            .map_err(|_| AuthError::SecretUnavailable)?;
        let serialized = serde_json::to_string(session).map_err(|_| AuthError::SecretCorrupt)?;
        entry
            .set_password(&serialized)
            .map_err(|_| AuthError::SecretUnavailable)
    }

    fn delete_session(&self) -> Result<(), AuthError> {
        let entry = keyring::Entry::new(SERVICE_NAME, SESSION_NAME)
            .map_err(|_| AuthError::SecretUnavailable)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(AuthError::SecretUnavailable),
        }
    }
}

struct TokenState {
    access_token: Option<String>,
    refresh_token: Option<String>,
    account_id: Option<String>,
    authorized_at: Option<String>,
    expires_at_ms: u64,
    scopes: Vec<String>,
}

pub struct TokenManager {
    client_id: String,
    secrets: Arc<dyn SecretStore>,
    http: Arc<dyn HttpTransport>,
    sleeper: Arc<dyn Sleeper>,
    now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
    state: Mutex<TokenState>,
    refresh_lock: Mutex<()>,
}

impl TokenManager {
    pub fn new(
        client_id: String,
        secrets: Arc<dyn SecretStore>,
        http: Arc<dyn HttpTransport>,
    ) -> Self {
        Self {
            client_id,
            secrets,
            http,
            sleeper: Arc::new(TokioSleeper),
            now_ms: Arc::new(system_now_ms),
            state: Mutex::new(TokenState {
                access_token: None,
                refresh_token: None,
                account_id: None,
                authorized_at: None,
                expires_at_ms: 0,
                scopes: Vec::new(),
            }),
            refresh_lock: Mutex::new(()),
        }
    }

    pub async fn restore(&self) -> Result<bool, AuthError> {
        let session = self.secrets.get_session()?;
        let Some(session) = session else {
            return Ok(false);
        };
        {
            let mut state = self.state.lock().await;
            state.account_id = Some(session.account_id);
            state.refresh_token = Some(session.refresh_token);
            state.authorized_at = Some(session.authorized_at);
        }
        self.refresh_access_token(true)
            .await
            .map(|_| true)
            .map_err(|error| match error {
                TokenError::ReauthorizationRequired => AuthError::ReauthorizationRequired,
                TokenError::Unavailable(message) => AuthError::Message(message),
            })
    }

    pub async fn accept(&self, grant: TokenGrant) -> Result<(), AuthError> {
        if grant.refresh_token.is_none() {
            return Err(AuthError::ReauthorizationRequired);
        }
        let authorized_at = iso_now((self.now_ms)());
        let mut state = self.state.lock().await;
        state.authorized_at = Some(authorized_at);
        apply_grant(&mut state, &grant, (self.now_ms)());
        Ok(())
    }

    pub async fn commit_account(&self, account_id: String) -> Result<(), AuthError> {
        let state = self.state.lock().await;
        let refresh_token = state
            .refresh_token
            .clone()
            .ok_or(AuthError::ReauthorizationRequired)?;
        let authorized_at = state
            .authorized_at
            .clone()
            .ok_or(AuthError::ReauthorizationRequired)?;
        drop(state);
        self.secrets.set_session(&StoredAuthSession {
            account_id: account_id.clone(),
            refresh_token,
            authorized_at,
        })?;
        self.state.lock().await.account_id = Some(account_id);
        Ok(())
    }

    pub async fn clear(&self) -> Result<(), AuthError> {
        let mut state = self.state.lock().await;
        *state = TokenState {
            access_token: None,
            refresh_token: None,
            account_id: None,
            authorized_at: None,
            expires_at_ms: 0,
            scopes: Vec::new(),
        };
        drop(state);
        self.secrets.delete_session()
    }

    async fn refresh_access_token(&self, force: bool) -> Result<String, TokenError> {
        let _guard = self.refresh_lock.lock().await;
        if !force {
            let state = self.state.lock().await;
            if let Some(token) = usable_token(&state, (self.now_ms)(), false) {
                return Ok(token);
            }
        }
        let refresh_token = self
            .state
            .lock()
            .await
            .refresh_token
            .clone()
            .ok_or(TokenError::ReauthorizationRequired)?;
        let grant = match request_token(
            self.http.as_ref(),
            self.sleeper.as_ref(),
            self.now_ms.as_ref(),
            &[
                ("client_id", self.client_id.as_str()),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token.as_str()),
            ],
            false,
        )
        .await
        {
            Ok(grant) => grant,
            Err(AuthError::Message(message)) if message.contains("invalid_grant") => {
                let _ = self.clear().await;
                return Err(TokenError::ReauthorizationRequired);
            }
            Err(AuthError::ReauthorizationRequired) => {
                return Err(TokenError::ReauthorizationRequired)
            }
            Err(error) => return Err(TokenError::Unavailable(error.to_string())),
        };
        let mut state = self.state.lock().await;
        let account_id = state.account_id.clone();
        let authorized_at = state.authorized_at.clone();
        let new_refresh = grant.refresh_token.clone();
        apply_grant(&mut state, &grant, (self.now_ms)());
        drop(state);
        if let (Some(refresh_token), Some(account_id), Some(authorized_at)) =
            (new_refresh, account_id, authorized_at)
        {
            self.secrets
                .set_session(&StoredAuthSession {
                    account_id,
                    refresh_token,
                    authorized_at,
                })
                .map_err(|error| TokenError::Unavailable(error.to_string()))?;
        }
        self.state
            .lock()
            .await
            .access_token
            .clone()
            .ok_or(TokenError::ReauthorizationRequired)
    }
}

fn usable_token(state: &TokenState, now_ms: u64, force: bool) -> Option<String> {
    if force {
        return None;
    }
    let token = state.access_token.clone()?;
    if now_ms + 30_000 < state.expires_at_ms {
        Some(token)
    } else {
        None
    }
}

fn apply_grant(state: &mut TokenState, grant: &TokenGrant, now_ms: u64) {
    state.access_token = Some(grant.access_token.clone());
    state.scopes = grant.scope.split_whitespace().map(str::to_owned).collect();
    state.expires_at_ms = now_ms.saturating_add(grant.expires_in_seconds.saturating_mul(1_000));
    if grant.refresh_token.is_some() {
        state.refresh_token = grant.refresh_token.clone();
    }
}

#[async_trait]
impl AccessTokenSource for TokenManager {
    async fn access_token(&self, force_refresh: bool) -> Result<String, TokenError> {
        if !force_refresh {
            let state = self.state.lock().await;
            if let Some(token) = usable_token(&state, (self.now_ms)(), false) {
                return Ok(token);
            }
        }
        self.refresh_access_token(force_refresh).await
    }
}

pub struct Loopback {
    pub redirect_uri: String,
    result: oneshot::Receiver<Result<String, AuthError>>,
    cancel: Option<oneshot::Sender<()>>,
}

impl Loopback {
    pub async fn wait(self) -> Result<String, AuthError> {
        self.result.await.unwrap_or(Err(AuthError::Cancelled))
    }

    pub fn cancel(mut self) {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
    }
}

pub async fn start_loopback(expected_state: String) -> Result<Loopback, AuthError> {
    let listener = TcpListener::bind((LOOPBACK_HOST, 0)).await.map_err(|_| {
        AuthError::Message("The local authorization callback could not start".to_owned())
    })?;
    let port = listener
        .local_addr()
        .map_err(|_| {
            AuthError::Message("The local authorization callback could not start".to_owned())
        })?
        .port();
    let (result_tx, result_rx) = oneshot::channel();
    let (cancel_tx, mut cancel_rx) = oneshot::channel();
    tokio::spawn(async move {
        let outcome = tokio::select! {
            _ = &mut cancel_rx => Err(AuthError::Cancelled),
            _ = tokio::time::sleep(Duration::from_secs(5 * 60)) => Err(AuthError::Timeout),
            incoming = listener.accept() => {
                match incoming {
                    Ok((mut socket, _)) => handle_callback(&mut socket, &expected_state).await,
                    Err(_) => Err(AuthError::Callback("Spotify callback could not be processed".to_owned())),
                }
            }
        };
        let _ = result_tx.send(outcome);
    });
    Ok(Loopback {
        redirect_uri: format!("http://{LOOPBACK_HOST}:{port}{LOOPBACK_PATH}"),
        result: result_rx,
        cancel: Some(cancel_tx),
    })
}

async fn handle_callback(
    socket: &mut tokio::net::TcpStream,
    expected_state: &str,
) -> Result<String, AuthError> {
    let mut buffer = vec![0u8; 8192];
    let read = socket.read(&mut buffer).await.unwrap_or(0);
    let request = String::from_utf8_lossy(&buffer[..read]);
    let first = request.lines().next().unwrap_or("");
    let path = first.split_whitespace().nth(1).unwrap_or("/");
    let (path_only, query) = path.split_once('?').unwrap_or((path, ""));
    if path_only != LOOPBACK_PATH {
        let _ = write_text(socket, 404, "Not found").await;
        return Err(AuthError::Callback(
            "Spotify callback could not be processed".to_owned(),
        ));
    }
    let state = query_param(query, "state");
    if validate_oauth_state(expected_state, state.as_deref()).is_err() {
        let _ = write_text(
            socket,
            400,
            "Authorization validation failed. Return to UmrooFM to retry.",
        )
        .await;
        return Err(AuthError::StateMismatch);
    }
    if query_param(query, "error").is_some() {
        let _ = write_text(
            socket,
            400,
            "Authorization was not granted. Return to UmrooFM to retry.",
        )
        .await;
        return Err(AuthError::Denied);
    }
    let Some(code) = query_param(query, "code").filter(|code| !code.is_empty()) else {
        let _ = write_text(
            socket,
            400,
            "Authorization callback was incomplete. Return to UmrooFM to retry.",
        )
        .await;
        return Err(AuthError::Callback(
            "Spotify callback did not include an authorization code".to_owned(),
        ));
    };
    let page = "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>UmrooFM authorization complete</title><body style=\"font-family:system-ui;background:#0B0A08;color:#E8DCC8;padding:3rem\"><h1>Authorization complete</h1><p>You can close this tab and return to UmrooFM.</p></body></html>";
    let _ = write_html(socket, page).await;
    Ok(code)
}

async fn write_text(
    socket: &mut tokio::net::TcpStream,
    status: u16,
    body: &str,
) -> std::io::Result<()> {
    let reason = if status == 404 {
        "Not Found"
    } else {
        "Bad Request"
    };
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(response.as_bytes()).await
}

async fn write_html(socket: &mut tokio::net::TcpStream, body: &str) -> std::io::Result<()> {
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(response.as_bytes()).await
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        if name == key {
            return Some(percent_decode(value));
        }
    }
    None
}

fn percent_decode(value: &str) -> String {
    let mut output = Vec::new();
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(
                std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or(""),
                16,
            ) {
                output.push(byte);
                index += 3;
                continue;
            }
        }
        if bytes[index] == b'+' {
            output.push(b' ');
        } else {
            output.push(bytes[index]);
        }
        index += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

pub async fn request_token(
    http: &dyn HttpTransport,
    sleeper: &dyn Sleeper,
    now_ms: &(dyn Fn() -> u64 + Send + Sync),
    fields: &[(&str, &str)],
    require_refresh: bool,
) -> Result<TokenGrant, AuthError> {
    let mut retried = false;
    loop {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields.iter().copied())
            .finish()
            .into_bytes();
        let response = http
            .execute(
                "POST",
                "https://accounts.spotify.com/api/token",
                &[(
                    "Content-Type",
                    "application/x-www-form-urlencoded".to_owned(),
                )],
                Some(body.clone()),
            )
            .await
            .map_err(|_| AuthError::Message("Spotify token request failed".to_owned()))?;
        if response.status == 429 && !retried {
            let delay = parse_retry_after_ms(
                response.headers.get("retry-after").map(String::as_str),
                now_ms(),
            );
            sleeper.sleep_ms(delay).await;
            retried = true;
            continue;
        }
        let payload: serde_json::Value =
            serde_json::from_slice(&response.body).unwrap_or(serde_json::Value::Null);
        if !(200..300).contains(&response.status) {
            let code = payload
                .get("error")
                .and_then(|value| value.as_str())
                .unwrap_or("token_error");
            let description = payload
                .get("error_description")
                .and_then(|value| value.as_str())
                .unwrap_or("Spotify token request failed");
            return Err(AuthError::Message(format!("{code}: {description}")));
        }
        let access_token = payload
            .get("access_token")
            .and_then(|value| value.as_str())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                AuthError::Message(
                    "invalid_response: Spotify returned an invalid token response".to_owned(),
                )
            })?;
        let token_type = payload
            .get("token_type")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        if token_type != "Bearer" {
            return Err(AuthError::Message(
                "invalid_response: Spotify returned an invalid token response".to_owned(),
            ));
        }
        let refresh_token = payload
            .get("refresh_token")
            .and_then(|value| value.as_str())
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        if require_refresh && refresh_token.is_none() {
            return Err(AuthError::Message(
                "invalid_response: Spotify returned an invalid token response".to_owned(),
            ));
        }
        let expires_in_seconds = payload
            .get("expires_in")
            .and_then(|value| value.as_u64())
            .unwrap_or(0);
        if expires_in_seconds == 0 {
            return Err(AuthError::Message(
                "invalid_response: Spotify returned an invalid token response".to_owned(),
            ));
        }
        return Ok(TokenGrant {
            access_token: access_token.to_owned(),
            expires_in_seconds,
            refresh_token,
            scope: payload
                .get("scope")
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .to_owned(),
        });
    }
}

pub struct AuthCancel(pub Arc<AtomicBool>);

pub async fn authorize(
    http: Arc<dyn HttpTransport>,
    client_id: &str,
    cancelled: Arc<AtomicBool>,
) -> Result<TokenGrant, AuthError> {
    let verifier = generate_code_verifier(64)?;
    let challenge = create_code_challenge(&verifier);
    let state = generate_oauth_state();
    let loopback = start_loopback(state.clone()).await?;
    let redirect_uri = loopback.redirect_uri.clone();
    let result = loopback.result;
    let cancel = loopback.cancel;
    let authorize_url = {
        let mut url = url::Url::parse("https://accounts.spotify.com/authorize")
            .map_err(|_| AuthError::Message("Authorization URL could not be built".to_owned()))?;
        url.query_pairs_mut()
            .append_pair("client_id", client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("state", &state)
            .append_pair("scope", &REQUIRED_SCOPES.join(" "))
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", &challenge);
        url
    };
    crate::platform::open_external_url(authorize_url.as_str()).map_err(AuthError::Message)?;
    let code = tokio::select! {
        _ = wait_cancel(cancelled) => {
            if let Some(cancel) = cancel {
                let _ = cancel.send(());
            }
            return Err(AuthError::Cancelled);
        }
        result = result => result.unwrap_or(Err(AuthError::Cancelled))?,
    };
    request_token(
        http.as_ref(),
        &TokioSleeper,
        &system_now_ms,
        &[
            ("client_id", client_id),
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &redirect_uri),
            ("code_verifier", &verifier),
        ],
        true,
    )
    .await
}

async fn wait_cancel(cancelled: Arc<AtomicBool>) {
    while !cancelled.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn iso_now(now_ms: u64) -> String {
    let seconds = now_ms / 1_000;
    let millis = now_ms % 1_000;
    format_rfc3339(seconds, millis)
}

fn format_rfc3339(seconds: u64, millis: u64) -> String {
    let days = seconds / 86_400;
    let time = seconds % 86_400;
    let hours = time / 3_600;
    let minutes = (time % 3_600) / 60;
    let secs = time % 60;
    let (year, month, day) = civil_from_days(days as i64);
    format!("{year:04}-{month:02}-{day:02}T{hours:02}:{minutes:02}:{secs:02}.{millis:03}Z")
}

fn civil_from_days(days_since_epoch: i64) -> (i32, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year as i32, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_the_rfc7636_s256_example() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            create_code_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let generated = generate_code_verifier(64).unwrap();
        assert_eq!(generated.len(), 64);
        assert!(generated
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "-._~".contains(character)));
        let state = generate_oauth_state();
        assert!(state.len() >= 32);
        assert!(state
            .chars()
            .all(|character| character.is_ascii_alphanumeric()
                || character == '-'
                || character == '_'));
        assert_eq!(
            validate_oauth_state("expected", Some("different")),
            Err(AuthError::StateMismatch)
        );
        assert!(validate_oauth_state("expected", Some("expected")).is_ok());
    }

    #[tokio::test]
    async fn callback_accepts_a_matching_state_and_rejects_a_mismatch() {
        let loopback = start_loopback("expected-state".to_owned()).await.unwrap();
        let uri = loopback.redirect_uri.clone();
        let client = reqwest::Client::new();
        let response = client
            .get(format!("{uri}?code=abc&state=expected-state"))
            .send()
            .await
            .unwrap();
        assert!(response.status().is_success());
        assert_eq!(loopback.wait().await.unwrap(), "abc");

        let loopback = start_loopback("expected-state".to_owned()).await.unwrap();
        let uri = loopback.redirect_uri.clone();
        let response = client
            .get(format!("{uri}?code=abc&state=other"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
        assert!(matches!(
            loopback.wait().await,
            Err(AuthError::StateMismatch)
        ));
    }

    #[tokio::test]
    async fn invalid_grant_clears_the_stored_session() {
        let secrets = Arc::new(MemorySecretStore::new());
        secrets
            .set_session(&StoredAuthSession {
                account_id: "account".to_owned(),
                refresh_token: "refresh-old".to_owned(),
                authorized_at: "2026-01-01T00:00:00.000Z".to_owned(),
            })
            .unwrap();
        let http = Arc::new(ScriptHttp {
            status: 400,
            body: br#"{"error":"invalid_grant","error_description":"revoked"}"#.to_vec(),
        });
        let manager = TokenManager::new("clientid123".to_owned(), secrets.clone(), http);
        let error = manager.restore().await.unwrap_err();
        assert!(matches!(error, AuthError::ReauthorizationRequired));
        assert!(secrets.get_session().unwrap().is_none());
    }

    struct ScriptHttp {
        status: u16,
        body: Vec<u8>,
    }

    #[async_trait]
    impl HttpTransport for ScriptHttp {
        async fn execute(
            &self,
            _method: &str,
            _url: &str,
            _headers: &[(&str, String)],
            _body: Option<Vec<u8>>,
        ) -> Result<crate::spotify::HttpResponse, String> {
            Ok(crate::spotify::HttpResponse {
                status: self.status,
                headers: Default::default(),
                body: self.body.clone(),
            })
        }
    }
}
