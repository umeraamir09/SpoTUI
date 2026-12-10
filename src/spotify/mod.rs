use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

use crate::api_error::{ApiFailure, TokenError};
use crate::discovery::{MediaItem, MediaKind, Paged, PlaylistSummary, QueueSnapshot};
use crate::playback::{ItemKind, PlaybackDevice, PlaybackItem, PlaybackSnapshot, RepeatState};

const API_BASE: &str = "https://api.spotify.com/v1";
const DEFAULT_RETRY_AFTER_MS: u64 = 1_000;
const MAX_RETRY_AFTER_MS: u64 = 5 * 60 * 1_000;

pub fn parse_retry_after_ms(value: Option<&str>, now_ms: u64) -> u64 {
    let Some(value) = value else {
        return DEFAULT_RETRY_AFTER_MS;
    };
    if let Ok(seconds) = value.parse::<f64>() {
        if seconds.is_finite() && seconds >= 0.0 {
            return ((seconds * 1_000.0).ceil() as u64).min(MAX_RETRY_AFTER_MS);
        }
    }
    if let Ok(date) = httpdate::parse_http_date(value) {
        let date_ms = date
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0);
        return date_ms.saturating_sub(now_ms).min(MAX_RETRY_AFTER_MS);
    }
    DEFAULT_RETRY_AFTER_MS
}

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

#[async_trait]
pub trait HttpTransport: Send + Sync {
    async fn execute(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: Option<Vec<u8>>,
    ) -> Result<HttpResponse, String>;
}

#[async_trait]
pub trait AccessTokenSource: Send + Sync {
    async fn access_token(&self, force_refresh: bool) -> Result<String, TokenError>;
}

#[async_trait]
pub trait Sleeper: Send + Sync {
    async fn sleep_ms(&self, milliseconds: u64);
}

pub struct TokioSleeper;

#[async_trait]
impl Sleeper for TokioSleeper {
    async fn sleep_ms(&self, milliseconds: u64) {
        tokio::time::sleep(Duration::from_millis(milliseconds)).await;
    }
}

pub struct ReqwestTransport {
    client: reqwest::Client,
}

impl ReqwestTransport {
    pub fn new() -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent("SpoTUI/1.0")
            .build()
            .map_err(|_| "HTTP client could not be created".to_owned())?;
        Ok(Self { client })
    }
}

#[async_trait]
impl HttpTransport for ReqwestTransport {
    async fn execute(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: Option<Vec<u8>>,
    ) -> Result<HttpResponse, String> {
        let method = method
            .parse::<reqwest::Method>()
            .map_err(|_| "Invalid HTTP method".to_owned())?;
        let mut request = self.client.request(method, url);
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        if let Some(body) = body {
            request = request.body(body);
        }
        let response = request
            .send()
            .await
            .map_err(|_| "Spotify could not be reached".to_owned())?;
        let status = response.status().as_u16();
        let mut header_map = HashMap::new();
        for (name, value) in response.headers() {
            if let Ok(text) = value.to_str() {
                header_map.insert(name.as_str().to_ascii_lowercase(), text.to_owned());
            }
        }
        let body = response
            .bytes()
            .await
            .map_err(|_| "Spotify could not be reached".to_owned())?
            .to_vec();
        Ok(HttpResponse {
            status,
            headers: header_map,
            body,
        })
    }
}

#[derive(Clone)]
pub struct SpotifyClient {
    http: Arc<dyn HttpTransport>,
    tokens: Arc<dyn AccessTokenSource>,
    sleeper: Arc<dyn Sleeper>,
    now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
}

impl SpotifyClient {
    pub fn new(
        http: Arc<dyn HttpTransport>,
        tokens: Arc<dyn AccessTokenSource>,
        sleeper: Arc<dyn Sleeper>,
        now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
    ) -> Self {
        Self {
            http,
            tokens,
            sleeper,
            now_ms,
        }
    }

    pub fn production(tokens: Arc<dyn AccessTokenSource>) -> Result<Self, String> {
        Ok(Self::new(
            Arc::new(ReqwestTransport::new()?),
            tokens,
            Arc::new(TokioSleeper),
            Arc::new(system_now_ms),
        ))
    }

    pub async fn current_user(&self) -> Result<UserProfile, ApiFailure> {
        let response = self.send("GET", "/me", &[], None).await?;
        let payload = json_body(&response)?;
        parse_profile(&payload)
    }

    pub async fn playback_state(&self) -> Result<Option<PlaybackSnapshot>, ApiFailure> {
        let response = self
            .send(
                "GET",
                "/me/player?additional_types=track%2Cepisode",
                &[],
                None,
            )
            .await?;
        if response.status == 204 {
            return Ok(None);
        }
        let payload = json_body(&response)?;
        parse_playback(&payload).map(Some)
    }

    pub async fn devices(&self) -> Result<Vec<PlaybackDevice>, ApiFailure> {
        let response = self.send("GET", "/me/player/devices", &[], None).await?;
        let payload = json_body(&response)?;
        let devices = payload
            .get("devices")
            .and_then(Value::as_array)
            .ok_or(ApiFailure::InvalidResponse)?;
        devices.iter().map(parse_device).collect()
    }

    pub async fn search_tracks(
        &self,
        query: &str,
        offset: u32,
    ) -> Result<Paged<MediaItem>, ApiFailure> {
        let path = with_query(
            "/search",
            &[
                ("q", Some(query)),
                ("type", Some("track")),
                ("limit", Some("10")),
                ("offset", Some(&offset.to_string())),
            ],
        );
        let payload = json_body(&self.send("GET", &path, &[], None).await?)?;
        let tracks = payload.get("tracks").ok_or(ApiFailure::InvalidResponse)?;
        parse_media_page(tracks, |item| parse_media_track(item).map(Some))
    }

    pub async fn queue(&self) -> Result<QueueSnapshot, ApiFailure> {
        let payload = json_body(&self.send("GET", "/me/player/queue", &[], None).await?)?;
        let currently_playing = match payload.get("currently_playing") {
            Some(Value::Null) | None => None,
            Some(item) => Some(parse_media_item(item)?),
        };
        let items = payload
            .get("queue")
            .and_then(Value::as_array)
            .ok_or(ApiFailure::InvalidResponse)?
            .iter()
            .map(parse_media_item)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(QueueSnapshot {
            currently_playing,
            items,
        })
    }

    pub async fn saved_tracks(&self, offset: u32) -> Result<Paged<MediaItem>, ApiFailure> {
        let path = with_query(
            "/me/tracks",
            &[("limit", Some("20")), ("offset", Some(&offset.to_string()))],
        );
        let payload = json_body(&self.send("GET", &path, &[], None).await?)?;
        parse_media_page(&payload, |item| {
            item.get("track").map(parse_media_track).transpose()
        })
    }

    pub async fn playlists(&self, offset: u32) -> Result<Paged<PlaylistSummary>, ApiFailure> {
        let path = with_query(
            "/me/playlists",
            &[("limit", Some("20")), ("offset", Some(&offset.to_string()))],
        );
        let payload = json_body(&self.send("GET", &path, &[], None).await?)?;
        parse_page(&payload, parse_playlist)
    }

    pub async fn playlist_items(
        &self,
        playlist_id: &str,
        offset: u32,
    ) -> Result<Paged<MediaItem>, ApiFailure> {
        let path = with_query(
            &format!("/playlists/{}/items", encode_path(playlist_id)),
            &[
                ("limit", Some("20")),
                ("offset", Some(&offset.to_string())),
                ("additional_types", Some("track,episode")),
            ],
        );
        let payload = json_body(&self.send("GET", &path, &[], None).await?)?;
        let mut page = parse_media_page(&payload, |item| match item.get("item") {
            Some(Value::Null) | None => Ok(None),
            Some(item) => parse_media_item(item).map(Some),
        })?;
        page.items
            .retain(|item| !item.title.is_empty() || item.uri.is_some());
        Ok(page)
    }

    pub async fn play(&self, device_id: Option<&str>) -> Result<(), ApiFailure> {
        self.void("PUT", &player_path("/me/player/play", device_id), None)
            .await
    }

    pub async fn play_uris(
        &self,
        uris: &[String],
        device_id: Option<&str>,
    ) -> Result<(), ApiFailure> {
        let body = serde_json::json!({ "uris": uris });
        self.void(
            "PUT",
            &player_path("/me/player/play", device_id),
            Some(body),
        )
        .await
    }

    pub async fn play_context(
        &self,
        context_uri: &str,
        offset_uri: Option<&str>,
        device_id: Option<&str>,
    ) -> Result<(), ApiFailure> {
        let mut body = serde_json::json!({ "context_uri": context_uri });
        if let Some(offset_uri) = offset_uri {
            body["offset"] = serde_json::json!({ "uri": offset_uri });
        }
        self.void(
            "PUT",
            &player_path("/me/player/play", device_id),
            Some(body),
        )
        .await
    }

    pub async fn add_to_queue(&self, uri: &str, device_id: Option<&str>) -> Result<(), ApiFailure> {
        let path = with_query(
            "/me/player/queue",
            &[("uri", Some(uri)), ("device_id", device_id)],
        );
        self.void("POST", &path, None).await
    }

    pub async fn save_to_library(&self, uri: &str) -> Result<(), ApiFailure> {
        let path = with_query("/me/library", &[("uris", Some(uri))]);
        self.void("PUT", &path, None).await
    }

    pub async fn add_to_playlist(&self, playlist_id: &str, uri: &str) -> Result<(), ApiFailure> {
        let path = format!("/playlists/{}/items", encode_path(playlist_id));
        self.void("POST", &path, Some(serde_json::json!({ "uris": [uri] })))
            .await
    }

    pub async fn pause(&self, device_id: Option<&str>) -> Result<(), ApiFailure> {
        self.void("PUT", &player_path("/me/player/pause", device_id), None)
            .await
    }

    pub async fn next(&self, device_id: Option<&str>) -> Result<(), ApiFailure> {
        self.void("POST", &player_path("/me/player/next", device_id), None)
            .await
    }

    pub async fn previous(&self, device_id: Option<&str>) -> Result<(), ApiFailure> {
        self.void("POST", &player_path("/me/player/previous", device_id), None)
            .await
    }

    pub async fn seek(&self, position_ms: u32, device_id: Option<&str>) -> Result<(), ApiFailure> {
        let path = with_query(
            "/me/player/seek",
            &[
                ("position_ms", Some(&position_ms.to_string())),
                ("device_id", device_id),
            ],
        );
        self.void("PUT", &path, None).await
    }

    pub async fn set_volume(
        &self,
        volume_percent: u8,
        device_id: Option<&str>,
    ) -> Result<(), ApiFailure> {
        let path = with_query(
            "/me/player/volume",
            &[
                ("volume_percent", Some(&volume_percent.to_string())),
                ("device_id", device_id),
            ],
        );
        self.void("PUT", &path, None).await
    }

    pub async fn set_shuffle(
        &self,
        enabled: bool,
        device_id: Option<&str>,
    ) -> Result<(), ApiFailure> {
        let path = with_query(
            "/me/player/shuffle",
            &[
                ("state", Some(if enabled { "true" } else { "false" })),
                ("device_id", device_id),
            ],
        );
        self.void("PUT", &path, None).await
    }

    pub async fn set_repeat(
        &self,
        state: RepeatState,
        device_id: Option<&str>,
    ) -> Result<(), ApiFailure> {
        let path = with_query(
            "/me/player/repeat",
            &[("state", Some(state.as_str())), ("device_id", device_id)],
        );
        self.void("PUT", &path, None).await
    }

    pub async fn transfer(&self, device_id: &str, play: bool) -> Result<(), ApiFailure> {
        let body = serde_json::json!({ "device_ids": [device_id], "play": play });
        self.void("PUT", "/me/player", Some(body)).await
    }

    async fn void(&self, method: &str, path: &str, body: Option<Value>) -> Result<(), ApiFailure> {
        let (headers, bytes) = match body {
            Some(body) => (
                vec![("Content-Type", "application/json".to_owned())],
                Some(serde_json::to_vec(&body).map_err(|_| ApiFailure::InvalidResponse)?),
            ),
            None => (Vec::new(), None),
        };
        self.send(method, path, &headers, bytes).await?;
        Ok(())
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, String)],
        body: Option<Vec<u8>>,
    ) -> Result<HttpResponse, ApiFailure> {
        if !path.starts_with('/') {
            return Err(ApiFailure::Network);
        }
        let mut refreshed = false;
        let mut rate_limit_retried = false;
        loop {
            let access_token = self
                .tokens
                .access_token(refreshed)
                .await
                .map_err(TokenError::into_api)?;
            let mut request_headers = vec![
                ("Accept", "application/json".to_owned()),
                ("Authorization", format!("Bearer {access_token}")),
            ];
            request_headers.extend(headers.iter().cloned());
            let response = self
                .http
                .execute(
                    method,
                    &format!("{API_BASE}{path}"),
                    &request_headers,
                    body.clone(),
                )
                .await
                .map_err(|_| ApiFailure::Network)?;
            if response.status == 401 && !refreshed {
                refreshed = true;
                continue;
            }
            if response.status == 429 {
                let retry_after_ms = parse_retry_after_ms(
                    response.headers.get("retry-after").map(String::as_str),
                    (self.now_ms)(),
                );
                if !rate_limit_retried {
                    self.sleeper.sleep_ms(retry_after_ms).await;
                    rate_limit_retried = true;
                    continue;
                }
                return Err(ApiFailure::RateLimit { retry_after_ms });
            }
            if !(200..300).contains(&response.status) {
                let message = json_body(&response)
                    .ok()
                    .and_then(|payload| {
                        payload
                            .get("error")
                            .and_then(|error| error.get("message"))
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                    })
                    .unwrap_or_else(|| "Spotify request failed".to_owned());
                return Err(ApiFailure::Status {
                    status: response.status,
                    message,
                });
            }
            return Ok(response);
        }
    }
}

fn player_path(path: &str, device_id: Option<&str>) -> String {
    with_query(path, &[("device_id", device_id)])
}

fn with_query(path: &str, values: &[(&str, Option<&str>)]) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    let mut any = false;
    for (name, value) in values {
        if let Some(value) = value {
            serializer.append_pair(name, value);
            any = true;
        }
    }
    if !any {
        return path.to_owned();
    }
    format!("{path}?{}", serializer.finish())
}

fn encode_path(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

fn json_body(response: &HttpResponse) -> Result<Value, ApiFailure> {
    serde_json::from_slice(&response.body).map_err(|_| ApiFailure::InvalidResponse)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserProfile {
    pub account_id: String,
    pub display_name: Option<String>,
    pub spotify_user_id: Option<String>,
    pub user_type: String,
    pub uri: String,
}

fn parse_profile(value: &Value) -> Result<UserProfile, ApiFailure> {
    let account_id = value
        .get("account_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .or_else(|| value.get("id").and_then(Value::as_str))
        .filter(|value| !value.is_empty())
        .ok_or(ApiFailure::InvalidResponse)?;
    Ok(UserProfile {
        account_id: account_id.to_owned(),
        display_name: value
            .get("display_name")
            .and_then(Value::as_str)
            .map(str::to_owned),
        spotify_user_id: value.get("id").and_then(Value::as_str).map(str::to_owned),
        user_type: value
            .get("type")
            .and_then(Value::as_str)
            .ok_or(ApiFailure::InvalidResponse)?
            .to_owned(),
        uri: value
            .get("uri")
            .and_then(Value::as_str)
            .ok_or(ApiFailure::InvalidResponse)?
            .to_owned(),
    })
}

fn parse_playback(value: &Value) -> Result<PlaybackSnapshot, ApiFailure> {
    let device = parse_device(value.get("device").ok_or(ApiFailure::InvalidResponse)?)?;
    let repeat_state = RepeatState::parse(
        value
            .get("repeat_state")
            .and_then(Value::as_str)
            .ok_or(ApiFailure::InvalidResponse)?,
    )
    .ok_or(ApiFailure::InvalidResponse)?;
    let item = match value.get("item") {
        Some(Value::Null) | None => None,
        Some(item) => Some(parse_playback_item(item)?),
    };
    Ok(PlaybackSnapshot {
        device,
        repeat_state,
        shuffle_state: value
            .get("shuffle_state")
            .and_then(Value::as_bool)
            .ok_or(ApiFailure::InvalidResponse)?,
        timestamp: value
            .get("timestamp")
            .and_then(Value::as_u64)
            .ok_or(ApiFailure::InvalidResponse)?,
        progress_ms: value
            .get("progress_ms")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32,
        is_playing: value
            .get("is_playing")
            .and_then(Value::as_bool)
            .ok_or(ApiFailure::InvalidResponse)?,
        item,
    })
}

fn parse_device(value: &Value) -> Result<PlaybackDevice, ApiFailure> {
    Ok(PlaybackDevice {
        id: optional_string(value, "id"),
        is_active: value
            .get("is_active")
            .and_then(Value::as_bool)
            .ok_or(ApiFailure::InvalidResponse)?,
        is_private_session: value
            .get("is_private_session")
            .and_then(Value::as_bool)
            .ok_or(ApiFailure::InvalidResponse)?,
        is_restricted: value
            .get("is_restricted")
            .and_then(Value::as_bool)
            .ok_or(ApiFailure::InvalidResponse)?,
        name: required_string(value, "name")?,
        device_type: required_string(value, "type")?,
        volume_percent: value
            .get("volume_percent")
            .and_then(Value::as_u64)
            .and_then(|volume| u8::try_from(volume).ok())
            .filter(|volume| *volume <= 100),
        supports_volume: value
            .get("supports_volume")
            .and_then(Value::as_bool)
            .ok_or(ApiFailure::InvalidResponse)?,
    })
}

fn parse_playback_item(value: &Value) -> Result<PlaybackItem, ApiFailure> {
    let kind = value
        .get("type")
        .and_then(Value::as_str)
        .ok_or(ApiFailure::InvalidResponse)?;
    match kind {
        "track" => {
            let album = value.get("album").ok_or(ApiFailure::InvalidResponse)?;
            Ok(PlaybackItem {
                kind: ItemKind::Track,
                id: optional_string(value, "id"),
                uri: optional_string(value, "uri"),
                title: required_string(value, "name")?,
                artists: names(value.get("artists"))?,
                album: Some(required_string(album, "name")?),
                duration_ms: number_u32(value, "duration_ms")?,
                image_url: largest_image(album.get("images")),
                is_local: value
                    .get("is_local")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        }
        "episode" => {
            let show = value.get("show").ok_or(ApiFailure::InvalidResponse)?;
            let images = value
                .get("images")
                .filter(|images| images.as_array().is_some_and(|images| !images.is_empty()));
            Ok(PlaybackItem {
                kind: ItemKind::Episode,
                id: optional_string(value, "id"),
                uri: optional_string(value, "uri"),
                title: required_string(value, "name")?,
                artists: vec![required_string(show, "name")?],
                album: Some(required_string(show, "name")?),
                duration_ms: number_u32(value, "duration_ms")?,
                image_url: largest_image(images.or_else(|| show.get("images"))),
                is_local: false,
            })
        }
        _ => Err(ApiFailure::InvalidResponse),
    }
}

fn parse_media_item(value: &Value) -> Result<MediaItem, ApiFailure> {
    match value.get("type").and_then(Value::as_str) {
        Some("track") => parse_media_track(value),
        Some("episode") => parse_media_episode(value),
        _ => Err(ApiFailure::InvalidResponse),
    }
}

fn parse_media_track(value: &Value) -> Result<MediaItem, ApiFailure> {
    let album = value.get("album").ok_or(ApiFailure::InvalidResponse)?;
    Ok(MediaItem {
        kind: MediaKind::Track,
        id: optional_string(value, "id"),
        uri: optional_string(value, "uri"),
        title: required_string(value, "name")?,
        artists: names(value.get("artists"))?,
        album: Some(required_string(album, "name")?),
        duration_ms: number_u32(value, "duration_ms")?,
        explicit: value
            .get("explicit")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        is_local: value
            .get("is_local")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        is_playable: value
            .get("is_playable")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        spotify_url: external_url(value),
    })
}

fn parse_media_episode(value: &Value) -> Result<MediaItem, ApiFailure> {
    let show = value.get("show").ok_or(ApiFailure::InvalidResponse)?;
    let show_name = required_string(show, "name")?;
    Ok(MediaItem {
        kind: MediaKind::Episode,
        id: optional_string(value, "id"),
        uri: optional_string(value, "uri"),
        title: required_string(value, "name")?,
        artists: vec![show_name.clone()],
        album: Some(show_name),
        duration_ms: number_u32(value, "duration_ms")?,
        explicit: value
            .get("explicit")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        is_local: false,
        is_playable: value
            .get("is_playable")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        spotify_url: external_url(value),
    })
}

fn parse_playlist(value: &Value) -> Result<PlaylistSummary, ApiFailure> {
    let owner = value.get("owner").ok_or(ApiFailure::InvalidResponse)?;
    let owner_name = optional_string(owner, "display_name")
        .filter(|name| !name.is_empty())
        .unwrap_or(required_string(owner, "id")?);
    Ok(PlaylistSummary {
        id: required_string(value, "id")?,
        uri: required_string(value, "uri")?,
        name: required_string(value, "name")?,
        owner: owner_name,
        total_items: value
            .get("items")
            .and_then(|items| items.get("total"))
            .and_then(Value::as_u64)
            .ok_or(ApiFailure::InvalidResponse)? as u32,
        is_public: value.get("public").and_then(Value::as_bool),
        spotify_url: external_url(value),
    })
}

fn parse_media_page(
    value: &Value,
    parse_item: impl Fn(&Value) -> Result<Option<MediaItem>, ApiFailure>,
) -> Result<Paged<MediaItem>, ApiFailure> {
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .ok_or(ApiFailure::InvalidResponse)?;
    let mut parsed = Vec::new();
    for item in items {
        if let Some(item) = parse_item(item)? {
            parsed.push(item);
        }
    }
    Ok(Paged {
        items: parsed,
        limit: number_u32(value, "limit").unwrap_or(0),
        offset: number_u32(value, "offset").unwrap_or(0),
        total: number_u32(value, "total").unwrap_or(0),
        has_next: value.get("next").is_some_and(|next| !next.is_null()),
        has_previous: value
            .get("previous")
            .is_some_and(|previous| !previous.is_null()),
    })
}

fn parse_page<T>(
    value: &Value,
    parse_item: impl Fn(&Value) -> Result<T, ApiFailure>,
) -> Result<Paged<T>, ApiFailure> {
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .ok_or(ApiFailure::InvalidResponse)?;
    Ok(Paged {
        items: items
            .iter()
            .map(parse_item)
            .collect::<Result<Vec<_>, _>>()?,
        limit: number_u32(value, "limit").unwrap_or(0),
        offset: number_u32(value, "offset").unwrap_or(0),
        total: number_u32(value, "total").unwrap_or(0),
        has_next: value.get("next").is_some_and(|next| !next.is_null()),
        has_previous: value
            .get("previous")
            .is_some_and(|previous| !previous.is_null()),
    })
}

fn largest_image(images: Option<&Value>) -> Option<String> {
    let images = images?.as_array()?;
    let mut best: Option<(u64, String)> = None;
    for image in images {
        let Some(url) = image.get("url").and_then(Value::as_str) else {
            continue;
        };
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            continue;
        }
        let area = image.get("width").and_then(Value::as_u64).unwrap_or(0)
            * image.get("height").and_then(Value::as_u64).unwrap_or(0);
        if best
            .as_ref()
            .is_none_or(|(best_area, _)| area >= *best_area)
        {
            best = Some((area, url.to_owned()));
        }
    }
    best.map(|(_, url)| url)
}

fn names(value: Option<&Value>) -> Result<Vec<String>, ApiFailure> {
    let Some(list) = value.and_then(Value::as_array) else {
        return Err(ApiFailure::InvalidResponse);
    };
    list.iter()
        .map(|artist| required_string(artist, "name"))
        .collect()
}

fn external_url(value: &Value) -> Option<String> {
    value
        .get("external_urls")
        .and_then(|urls| urls.get("spotify"))
        .and_then(Value::as_str)
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
        .map(str::to_owned)
}

fn required_string(value: &Value, key: &str) -> Result<String, ApiFailure> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(ApiFailure::InvalidResponse)
}

fn optional_string(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn number_u32(value: &Value, key: &str) -> Result<u32, ApiFailure> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|number| u32::try_from(number).ok())
        .ok_or(ApiFailure::InvalidResponse)
}

pub fn system_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct MockHttp {
        responses: Mutex<Vec<HttpResponse>>,
        requests: Mutex<Vec<(String, String, Option<String>)>>,
    }

    #[async_trait]
    impl HttpTransport for MockHttp {
        async fn execute(
            &self,
            method: &str,
            url: &str,
            headers: &[(&str, String)],
            _body: Option<Vec<u8>>,
        ) -> Result<HttpResponse, String> {
            let authorization = headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                .map(|(_, value)| value.clone());
            self.requests
                .lock()
                .unwrap()
                .push((method.to_owned(), url.to_owned(), authorization));
            self.responses
                .lock()
                .unwrap()
                .pop()
                .ok_or_else(|| "no scripted response".to_owned())
        }
    }

    struct ScriptTokens;

    #[async_trait]
    impl AccessTokenSource for ScriptTokens {
        async fn access_token(&self, force_refresh: bool) -> Result<String, TokenError> {
            Ok(if force_refresh {
                "access-new".to_owned()
            } else {
                "access-old".to_owned()
            })
        }
    }

    struct RecordingSleep(Mutex<Vec<u64>>);

    #[async_trait]
    impl Sleeper for RecordingSleep {
        async fn sleep_ms(&self, milliseconds: u64) {
            self.0.lock().unwrap().push(milliseconds);
        }
    }

    fn profile_json() -> Vec<u8> {
        br#"{"account_id":"account-stable","display_name":"Listener","id":"legacy-id","type":"user","uri":"spotify:user:legacy-id"}"#
            .to_vec()
    }

    #[test]
    fn retry_after_parses_seconds_dates_and_fallback() {
        assert_eq!(parse_retry_after_ms(Some("2"), 10_000), 2_000);
        assert_eq!(parse_retry_after_ms(Some("0.5"), 10_000), 500);
        assert_eq!(
            parse_retry_after_ms(Some("Thu, 01 Jan 1970 00:00:12 GMT"), 10_000),
            2_000
        );
        assert_eq!(parse_retry_after_ms(None, 10_000), 1_000);
        assert_eq!(parse_retry_after_ms(Some("not-a-date"), 10_000), 1_000);
    }

    #[tokio::test]
    async fn profile_request_sends_a_bearer_token_and_parses_the_account() {
        let http = Arc::new(MockHttp {
            responses: Mutex::new(vec![HttpResponse {
                status: 200,
                headers: HashMap::new(),
                body: profile_json(),
            }]),
            requests: Mutex::new(Vec::new()),
        });
        let client = SpotifyClient::new(
            http.clone(),
            Arc::new(ScriptTokens),
            Arc::new(RecordingSleep(Mutex::new(Vec::new()))),
            Arc::new(|| 10_000),
        );
        let profile = client.current_user().await.unwrap();
        assert_eq!(profile.account_id, "account-stable");
        let requests = http.requests.lock().unwrap();
        assert_eq!(requests[0].1, "https://api.spotify.com/v1/me");
        assert_eq!(requests[0].2.as_deref(), Some("Bearer access-old"));
    }

    #[tokio::test]
    async fn refreshes_once_on_401_and_retries_429_after_retry_after() {
        let http = Arc::new(MockHttp {
            responses: Mutex::new(vec![
                HttpResponse {
                    status: 200,
                    headers: HashMap::new(),
                    body: profile_json(),
                },
                HttpResponse {
                    status: 429,
                    headers: HashMap::from([("retry-after".to_owned(), "2".to_owned())]),
                    body: Vec::new(),
                },
                HttpResponse {
                    status: 401,
                    headers: HashMap::new(),
                    body: br#"{"error":{"status":401,"message":"expired"}}"#.to_vec(),
                },
            ]),
            requests: Mutex::new(Vec::new()),
        });
        let sleeps = Arc::new(RecordingSleep(Mutex::new(Vec::new())));
        let client = SpotifyClient::new(
            http.clone(),
            Arc::new(ScriptTokens),
            sleeps.clone(),
            Arc::new(|| 10_000),
        );
        client.current_user().await.unwrap();
        assert_eq!(http.requests.lock().unwrap().len(), 3);
        assert_eq!(
            http.requests.lock().unwrap()[1].2.as_deref(),
            Some("Bearer access-new")
        );
        assert_eq!(sleeps.0.lock().unwrap().as_slice(), &[2_000]);
    }

    #[tokio::test]
    async fn parses_playback_and_empty_player() {
        let playback = serde_json::json!({
            "device": {
                "id": "device-active",
                "is_active": true,
                "is_private_session": false,
                "is_restricted": false,
                "name": "Desk Speaker",
                "supports_volume": true,
                "type": "speaker",
                "volume_percent": 60
            },
            "is_playing": true,
            "item": {
                "album": {
                    "images": [{"height": 640, "url": "https://i.scdn.co/image/cover-large", "width": 640}],
                    "name": "Night Signals"
                },
                "artists": [{"name": "Signal Unit"}],
                "duration_ms": 240000,
                "id": "track-one",
                "is_local": false,
                "name": "Warm Receiver",
                "type": "track",
                "uri": "spotify:track:one"
            },
            "progress_ms": 30000,
            "repeat_state": "off",
            "shuffle_state": false,
            "timestamp": 1000
        });
        let parsed = parse_playback(&playback).unwrap();
        assert_eq!(parsed.item.unwrap().title, "Warm Receiver");
        let http = Arc::new(MockHttp {
            responses: Mutex::new(vec![HttpResponse {
                status: 204,
                headers: HashMap::new(),
                body: Vec::new(),
            }]),
            requests: Mutex::new(Vec::new()),
        });
        let client = SpotifyClient::new(
            http,
            Arc::new(ScriptTokens),
            Arc::new(RecordingSleep(Mutex::new(Vec::new()))),
            Arc::new(|| 0),
        );
        assert!(client.playback_state().await.unwrap().is_none());
    }
}
