use std::io::{stdout, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crossterm::event::{Event, EventStream};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use futures::StreamExt;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tokio::sync::{mpsc::unbounded_channel, Mutex};

use crate::api_error::ApiFailure;
use crate::artwork::{decode_image_bytes, rasterize_vinyl, DecodedImage};
use crate::auth::{authorize, AuthError, KeyringStore, TokenManager};
use crate::config::{environment_client_id, lyrics_directory, ConfigValues, FileConfigStore};
use crate::lyrics::{
    lrclib_url, lyrics_cache_key, lyrics_from_lrclib, read_local_lrc, LyricsTrackIdentity,
};
use crate::playback::PlaybackCommand;
use crate::spotify::HttpTransport;
use crate::spotify::{system_now_ms, ReqwestTransport, SpotifyClient, TokioSleeper};
use crate::ui::draw;
use crate::ui::model::{Effect, Model, Msg};
use crate::ui::theme::load_custom_theme_file;
use crate::ui::theme::RuntimeUiOptions;

struct Session {
    spotify: Arc<SpotifyClient>,
}

struct ArtworkMemory {
    url: String,
    image: Arc<DecodedImage>,
}

pub async fn run(options: RuntimeUiOptions) -> i32 {
    match run_inner(options).await {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("Unable to start UmrooFM.\n{error}");
            1
        }
    }
}

async fn run_inner(options: RuntimeUiOptions) -> Result<(), String> {
    let store = FileConfigStore::default_location();
    let values = store.read().unwrap_or(ConfigValues {
        client_id: None,
        theme_preset: None,
    });
    let custom = match &options.theme_file {
        Some(path) => Some(load_custom_theme_file(path).map_err(|error| error.to_string())?),
        None => None,
    };
    let client_id = environment_client_id().or(values.client_id);
    let mut model = Model::new(options, client_id, values.theme_preset, custom);
    let http = Arc::new(ReqwestTransport::new()?);
    let session = Arc::new(Mutex::new(None));
    match open_session(http.clone(), &model.client_id).await {
        Ok(Some(ready)) => {
            *session.lock().await = Some(ready);
            model.authed = true;
        }
        Ok(None) => {}
        Err(error) => model.auth_error = Some(error),
    }

    let mut terminal = enter_terminal()?;
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = leave_terminal();
        previous_hook(info);
    }));
    let result = event_loop(&mut terminal, &mut model, &store, http, session).await;
    leave_terminal()?;
    result
}

async fn open_session(
    http: Arc<ReqwestTransport>,
    client_id: &str,
) -> Result<Option<Session>, String> {
    if client_id.is_empty() {
        return Ok(None);
    }
    let tokens = Arc::new(TokenManager::new(
        client_id.to_owned(),
        Arc::new(KeyringStore),
        http.clone(),
    ));
    match tokens.restore().await {
        Ok(true) => Ok(Some(session_from(http, tokens))),
        Ok(false) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn session_from(http: Arc<ReqwestTransport>, tokens: Arc<TokenManager>) -> Session {
    Session {
        spotify: Arc::new(SpotifyClient::new(
            http,
            tokens,
            Arc::new(TokioSleeper),
            Arc::new(system_now_ms),
        )),
    }
}

async fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    model: &mut Model,
    store: &FileConfigStore,
    http: Arc<ReqwestTransport>,
    session: Arc<Mutex<Option<Session>>>,
) -> Result<(), String> {
    let (tx, mut rx) = unbounded_channel();
    let mut events = EventStream::new();
    let artwork = Arc::new(Mutex::new(None::<ArtworkMemory>));
    let mut auth_cancel = Arc::new(AtomicBool::new(false));
    loop {
        terminal
            .draw(|frame| draw::draw(frame, model))
            .map_err(|error| error.to_string())?;
        let mut effects = model.note_artwork_box(model.desired_vinyl);
        if model.quit {
            return Ok(());
        }
        tokio::select! {
            event = events.next() => {
                if let Some(Ok(event)) = event {
                    effects.extend(on_terminal_event(model, event));
                }
            }
            message = rx.recv() => {
                if let Some(message) = message {
                    if let Msg::Auth { result: Ok(_), .. } = &message {
                        if model.save_client_id {
                            let _ = store.set_client_id(&model.client_id);
                            model.save_client_id = false;
                        }
                    }
                    effects.extend(model.on_msg(message));
                }
            }
            _ = tokio::time::sleep(next_delay(model)) => {
                effects.extend(model.on_tick(system_now_ms()));
            }
        }
        if model.quit {
            return Ok(());
        }
        dispatch(
            model,
            http.clone(),
            session.clone(),
            &tx,
            artwork.clone(),
            &mut auth_cancel,
            effects,
        )
        .await;
    }
}

fn on_terminal_event(model: &mut Model, event: Event) -> Vec<Effect> {
    match event {
        Event::Key(key) => model.on_key(&key),
        Event::Mouse(mouse) => model.on_mouse(&mouse),
        Event::FocusGained => {
            model.terminal_focused = true;
            model.playback.terminal_focused = true;
            Vec::new()
        }
        Event::FocusLost => {
            model.terminal_focused = false;
            model.playback.terminal_focused = false;
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn next_delay(model: &Model) -> Duration {
    if !model.authed {
        return Duration::from_millis(250);
    }
    let now = system_now_ms();
    let mut wait = if model
        .playback
        .state
        .playback
        .as_ref()
        .is_some_and(|playback| playback.is_playing)
        && model.options.animations
        && model.terminal_focused
    {
        140
    } else {
        400
    };
    if model.next_playback_ms <= now
        || model.search_after_ms.is_some_and(|due| due <= now)
        || model.refresh_after_ms.is_some_and(|due| due <= now)
        || model.artwork_after_ms <= now
    {
        wait = 0;
    } else {
        for due in [
            Some(model.next_playback_ms),
            model.search_after_ms,
            model.refresh_after_ms,
            Some(model.artwork_after_ms),
        ]
        .into_iter()
        .flatten()
        {
            wait = wait.min(due.saturating_sub(now));
        }
    }
    Duration::from_millis(wait)
}

async fn dispatch(
    model: &mut Model,
    http: Arc<ReqwestTransport>,
    session: Arc<Mutex<Option<Session>>>,
    tx: &tokio::sync::mpsc::UnboundedSender<Msg>,
    artwork: Arc<Mutex<Option<ArtworkMemory>>>,
    auth_cancel: &mut Arc<AtomicBool>,
    effects: Vec<Effect>,
) {
    for effect in effects {
        match effect {
            Effect::Quit => model.quit = true,
            Effect::SaveClientId(client_id) => {
                let _ = FileConfigStore::default_location().set_client_id(&client_id);
            }
            Effect::SaveTheme(preset) => {
                let _ = FileConfigStore::default_location().set_theme_preset(&preset);
            }
            Effect::OpenUrl(url) => {
                if let Err(error) = crate::platform::open_external_url(&url) {
                    model.notice = Some(error);
                }
            }
            Effect::Authorize {
                generation,
                client_id,
            } => {
                auth_cancel.store(true, Ordering::SeqCst);
                let cancel = Arc::new(AtomicBool::new(false));
                *auth_cancel = cancel.clone();
                let http = http.clone();
                let session = session.clone();
                let tx = tx.clone();
                tokio::spawn(async move {
                    let result = sign_in(http, session, client_id, cancel).await;
                    let _ = tx.send(Msg::Auth { generation, result });
                });
            }
            Effect::RefreshPlayback => {
                let Some(client) = client_of(&session).await else {
                    continue;
                };
                let tx = tx.clone();
                tokio::spawn(async move {
                    let result = match tokio::try_join!(client.playback_state(), client.devices()) {
                        Ok((playback, devices)) => Ok((playback, devices)),
                        Err(error) => Err(error),
                    };
                    let _ = tx.send(Msg::Playback(result));
                });
            }
            Effect::Playback(command) => {
                spawn_action(&session, tx, "Updated playback.", move |client| async move {
                    run_playback_command(client.as_ref(), command).await
                }).await;
            }
            Effect::Search {
                generation,
                query,
                offset,
            } => {
                let Some(client) = client_of(&session).await else {
                    continue;
                };
                let tx = tx.clone();
                tokio::spawn(async move {
                    let _ = tx.send(Msg::Search {
                        generation,
                        result: client.search_tracks(&query, offset).await,
                    });
                });
            }
            Effect::RefreshQueue => {
                let Some(client) = client_of(&session).await else {
                    continue;
                };
                let tx = tx.clone();
                tokio::spawn(async move {
                    let _ = tx.send(Msg::Queue(client.queue().await));
                });
            }
            Effect::RefreshLibrary => {
                let Some(client) = client_of(&session).await else {
                    continue;
                };
                let liked = model.library.liked.offset;
                let playlists = model.library.playlists.offset;
                let tx = tx.clone();
                tokio::spawn(async move {
                    let result =
                        tokio::try_join!(client.saved_tracks(liked), client.playlists(playlists));
                    let _ = tx.send(Msg::Library(result));
                });
            }
            Effect::LoadPlaylist {
                generation,
                id,
                offset,
            } => {
                let Some(client) = client_of(&session).await else {
                    continue;
                };
                let tx = tx.clone();
                tokio::spawn(async move {
                    let _ = tx.send(Msg::PlaylistItems {
                        generation,
                        result: client.playlist_items(&id, offset).await,
                    });
                });
            }
            Effect::PlayUris { uris, device } => {
                spawn_action(&session, tx, "Playing.", move |client| async move {
                    client.play_uris(&uris, device.as_deref()).await
                })
                .await;
            }
            Effect::PlayContext {
                context,
                offset,
                device,
            } => {
                spawn_action(&session, tx, "Playing.", move |client| async move {
                    client
                        .play_context(&context, offset.as_deref(), device.as_deref())
                        .await
                })
                .await;
            }
            Effect::QueueUri { uri, device } => {
                spawn_action(
                    &session,
                    tx,
                    "Added to the queue.",
                    move |client| async move { client.add_to_queue(&uri, device.as_deref()).await },
                )
                .await;
            }
            Effect::SaveUri(uri) => {
                spawn_action(
                    &session,
                    tx,
                    "Saved to your library.",
                    move |client| async move { client.save_to_library(&uri).await },
                )
                .await;
            }
            Effect::AddToPlaylist { playlist, uri } => {
                spawn_action(
                    &session,
                    tx,
                    "Added to the playlist.",
                    move |client| async move { client.add_to_playlist(&playlist, &uri).await },
                )
                .await;
            }
            Effect::LoadLyrics { generation, track } => {
                let http = http.clone();
                let tx = tx.clone();
                tokio::spawn(async move {
                    let result = fetch_lyrics(http.as_ref(), &track).await;
                    let key = lyrics_cache_key(&track);
                    let _ = tx.send(Msg::Lyrics {
                        generation,
                        key,
                        result,
                    });
                });
            }
            Effect::LoadArtwork {
                generation,
                url,
                width,
                height,
                angle,
                reuse_image,
            } => {
                let cached = {
                    let memory = artwork.lock().await;
                    if reuse_image {
                        memory
                            .as_ref()
                            .filter(|item| item.url == url)
                            .map(|item| item.image.clone())
                    } else {
                        None
                    }
                };
                let http = http.clone();
                let tx = tx.clone();
                let artwork = artwork.clone();
                tokio::spawn(async move {
                    let frame = match load_artwork(http, &url, width, height, angle, cached).await {
                        Ok((image, frame)) => {
                            *artwork.lock().await = Some(ArtworkMemory { url, image });
                            Ok(frame)
                        }
                        Err(error) => Err(error),
                    };
                    let _ = tx.send(Msg::Artwork { generation, frame });
                });
            }
        }
    }
}

async fn client_of(session: &Arc<Mutex<Option<Session>>>) -> Option<Arc<SpotifyClient>> {
    session
        .lock()
        .await
        .as_ref()
        .map(|session| session.spotify.clone())
}

async fn spawn_action<F, Fut>(
    session: &Arc<Mutex<Option<Session>>>,
    tx: &tokio::sync::mpsc::UnboundedSender<Msg>,
    success: &'static str,
    action: F,
) where
    F: FnOnce(Arc<SpotifyClient>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<(), ApiFailure>> + Send,
{
    let Some(client) = client_of(session).await else {
        return;
    };
    let tx = tx.clone();
    tokio::spawn(async move {
        let result = action(client).await;
        let _ = tx.send(Msg::Action { result, success });
    });
}

async fn run_playback_command(
    client: &SpotifyClient,
    command: PlaybackCommand,
) -> Result<(), ApiFailure> {
    match command {
        PlaybackCommand::Play(device) => client.play(device.as_deref()).await,
        PlaybackCommand::Pause(device) => client.pause(device.as_deref()).await,
        PlaybackCommand::Next(device) => client.next(device.as_deref()).await,
        PlaybackCommand::Previous(device) => client.previous(device.as_deref()).await,
        PlaybackCommand::Seek {
            position_ms,
            device_id,
        } => client.seek(position_ms, device_id.as_deref()).await,
        PlaybackCommand::Volume { percent, device_id } => {
            client.set_volume(percent, device_id.as_deref()).await
        }
        PlaybackCommand::Shuffle { enabled, device_id } => {
            client.set_shuffle(enabled, device_id.as_deref()).await
        }
        PlaybackCommand::Repeat { state, device_id } => {
            client.set_repeat(state, device_id.as_deref()).await
        }
        PlaybackCommand::Transfer { device_id, play } => client.transfer(&device_id, play).await,
    }
}

async fn sign_in(
    http: Arc<ReqwestTransport>,
    session: Arc<Mutex<Option<Session>>>,
    client_id: String,
    cancel: Arc<AtomicBool>,
) -> Result<crate::spotify::UserProfile, AuthError> {
    let grant = authorize(http.clone(), &client_id, cancel).await?;
    let tokens = Arc::new(TokenManager::new(
        client_id,
        Arc::new(KeyringStore),
        http.clone(),
    ));
    tokens.accept(grant).await?;
    let ready = session_from(http, tokens.clone());
    let profile = ready
        .spotify
        .current_user()
        .await
        .map_err(|error| AuthError::Message(error.to_string()))?;
    tokens.commit_account(profile.account_id.clone()).await?;
    *session.lock().await = Some(ready);
    Ok(profile)
}

async fn fetch_lyrics(
    http: &ReqwestTransport,
    track: &LyricsTrackIdentity,
) -> Option<crate::lyrics::LyricsResult> {
    if let Some(local) = read_local_lrc(&lyrics_directory(), track) {
        return Some(local);
    }
    let response = http
        .execute(
            "GET",
            &lrclib_url(track),
            &[
                ("Accept", "application/json".to_owned()),
                ("User-Agent", "SpoTUI/1.0".to_owned()),
            ],
            None,
        )
        .await
        .ok()?;
    if response.status == 404 || !(200..300).contains(&response.status) {
        return None;
    }
    lyrics_from_lrclib(&serde_json::from_slice(&response.body).ok()?)
}

async fn load_artwork(
    http: Arc<ReqwestTransport>,
    url: &str,
    width: u16,
    height: u16,
    angle: f64,
    cached: Option<Arc<DecodedImage>>,
) -> Result<(Arc<DecodedImage>, crate::artwork::ArtworkFrame), String> {
    let image = if let Some(image) = cached {
        image
    } else {
        let response = http
            .execute("GET", url, &[], None)
            .await
            .map_err(|_| "Album artwork could not be downloaded.".to_owned())?;
        if !(200..300).contains(&response.status) {
            return Err("Album artwork could not be downloaded.".to_owned());
        }
        let bytes = response.body;
        Arc::new(
            tokio::task::spawn_blocking(move || decode_image_bytes(&bytes))
                .await
                .map_err(|_| "Album artwork could not be decoded.".to_owned())??,
        )
    };
    let raster_image = image.clone();
    let frame =
        tokio::task::spawn_blocking(move || rasterize_vinyl(&raster_image, width, height, angle))
            .await
            .map_err(|_| "Album artwork could not be rendered.".to_owned())??;
    Ok((image, frame))
}

fn enter_terminal() -> Result<Terminal<CrosstermBackend<std::io::Stdout>>, String> {
    enable_raw_mode().map_err(|error| error.to_string())?;
    let mut output = stdout();
    if let Err(error) = execute!(
        output,
        EnterAlternateScreen,
        crossterm::event::EnableMouseCapture,
        crossterm::event::EnableFocusChange
    ) {
        let _ = disable_raw_mode();
        return Err(error.to_string());
    }
    match Terminal::new(CrosstermBackend::new(output)) {
        Ok(terminal) => Ok(terminal),
        Err(error) => {
            let _ = leave_terminal();
            Err(error.to_string())
        }
    }
}

fn leave_terminal() -> Result<(), String> {
    let _ = disable_raw_mode();
    let mut output = stdout();
    execute!(
        output,
        crossterm::event::DisableMouseCapture,
        crossterm::event::DisableFocusChange,
        LeaveAlternateScreen,
        crossterm::cursor::Show
    )
    .map_err(|error| error.to_string())?;
    let _ = output.flush();
    Ok(())
}
