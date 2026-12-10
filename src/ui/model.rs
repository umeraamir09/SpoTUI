use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

use crate::api_error::{discovery_message, ApiFailure};
use crate::artwork::{rotation_angle, ArtworkFrame, ROTATION_FRAME_COUNT, ROTATION_INTERVAL_MS};
use crate::auth::AuthError;
use crate::discovery::{
    next_offset, page_status, remember_query, LibrarySection, LibraryState, LoadStatus, MediaItem,
    Paged, PlaylistSummary, QueueSnapshot, QueueState, SearchState,
};
use crate::input::{dispatch_global, Dispatch, GlobalCommand};
use crate::lyrics::{lyrics_cache_key, LyricsResult, LyricsStatus, LyricsTrackIdentity};
use crate::playback::{
    get_interpolated_progress_ms, PlaybackCommand, PlaybackController, PlaybackDevice,
    PlaybackSnapshot, SEEK_LARGE_MS, SEEK_SMALL_MS, VOLUME_STEP,
};
use crate::spotify::UserProfile;
use crate::ui::layout::{resolve_layout_mode, LayoutMode};
use crate::ui::theme::RuntimeUiOptions;
use crate::ui::theme::{self, AppTheme, CustomTheme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Player,
    Browse,
    Search,
    Library,
    Queue,
    Devices,
    Settings,
    Help,
}

impl Page {
    pub fn label(self) -> &'static str {
        match self {
            Self::Player => "PLAYER",
            Self::Browse => "BROWSE",
            Self::Search => "SEARCH",
            Self::Library => "LIBRARY",
            Self::Queue => "QUEUE",
            Self::Devices => "DEVICES",
            Self::Settings => "SETTINGS",
            Self::Help => "KEYS",
        }
    }
}

pub const NAV_PAGES: [Page; 6] = [
    Page::Player,
    Page::Browse,
    Page::Search,
    Page::Library,
    Page::Queue,
    Page::Devices,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextTab {
    Queue,
    Lyrics,
    Info,
    Device,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusTarget {
    Transport,
    Progress,
    Volume,
    Devices,
}

impl FocusTarget {
    pub fn label(self) -> &'static str {
        match self {
            Self::Transport => "TRANSPORT",
            Self::Progress => "PROGRESS",
            Self::Volume => "VOLUME",
            Self::Devices => "DEVICES",
        }
    }

    fn cycle(self, reverse: bool) -> Self {
        let order = [Self::Transport, Self::Progress, Self::Volume, Self::Devices];
        let index = order.iter().position(|target| *target == self).unwrap_or(0);
        let next = if reverse {
            (index + order.len() - 1) % order.len()
        } else {
            (index + 1) % order.len()
        };
        order[next]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Nav(Page),
    Settings,
    Help,
    Context(ContextTab),
    Toggle,
    Previous,
    NextTrack,
    Shuffle,
    Repeat,
    VolumeUp,
    VolumeDown,
    Mute,
    Progress,
    Row(usize),
    AuthSubmit,
}

#[derive(Debug)]
pub enum Effect {
    RefreshPlayback,
    Playback(PlaybackCommand),
    Search {
        generation: u64,
        query: String,
        offset: u32,
    },
    RefreshQueue,
    RefreshLibrary,
    LoadPlaylist {
        generation: u64,
        id: String,
        offset: u32,
    },
    PlayUris {
        uris: Vec<String>,
        device: Option<String>,
    },
    PlayContext {
        context: String,
        offset: Option<String>,
        device: Option<String>,
    },
    QueueUri {
        uri: String,
        device: Option<String>,
    },
    SaveUri(String),
    AddToPlaylist {
        playlist: String,
        uri: String,
    },
    LoadLyrics {
        generation: u64,
        track: LyricsTrackIdentity,
    },
    LoadArtwork {
        generation: u64,
        url: String,
        width: u16,
        height: u16,
        angle: f64,
        reuse_image: bool,
    },
    Authorize {
        generation: u64,
        client_id: String,
    },
    OpenUrl(String),
    SaveClientId(String),
    SaveTheme(String),
    Quit,
}

#[derive(Debug)]
pub enum Msg {
    Playback(Result<(Option<PlaybackSnapshot>, Vec<PlaybackDevice>), ApiFailure>),
    Search {
        generation: u64,
        result: Result<Paged<MediaItem>, ApiFailure>,
    },
    Queue(Result<QueueSnapshot, ApiFailure>),
    Library(Result<(Paged<MediaItem>, Paged<PlaylistSummary>), ApiFailure>),
    PlaylistItems {
        generation: u64,
        result: Result<Paged<MediaItem>, ApiFailure>,
    },
    Action {
        result: Result<(), ApiFailure>,
        success: &'static str,
    },
    Lyrics {
        generation: u64,
        key: String,
        result: Option<LyricsResult>,
    },
    Artwork {
        generation: u64,
        frame: Result<ArtworkFrame, String>,
    },
    Auth {
        generation: u64,
        result: Result<UserProfile, AuthError>,
    },
}

pub struct Model {
    pub options: RuntimeUiOptions,
    pub theme: AppTheme,
    pub custom: Option<CustomTheme>,
    pub authed: bool,
    pub client_id: String,
    pub save_client_id: bool,
    pub auth_input: String,
    pub auth_waiting: bool,
    pub auth_error: Option<String>,
    pub auth_generation: u64,
    pub page: Page,
    pub context: ContextTab,
    pub focus: FocusTarget,
    pub playback: PlaybackController,
    pub search: SearchState,
    pub search_input_focused: bool,
    pub queue: QueueState,
    pub library: LibraryState,
    pub lyrics_status: LyricsStatus,
    pub lyrics_key: Option<String>,
    pub lyrics: Option<LyricsResult>,
    pub lyrics_offset: Option<i32>,
    pub lyrics_generation: u64,
    pub artwork_url: Option<String>,
    pub artwork_frame: Option<ArtworkFrame>,
    pub artwork_message: Option<String>,
    pub frame_index: usize,
    pub artwork_generation: u64,
    pub artwork_inflight: bool,
    pub have_artwork_image: bool,
    pub notice: Option<String>,
    pub terminal_focused: bool,
    pub quit: bool,
    pub device_selected: usize,
    pub settings_index: usize,
    pub pending_add: Option<MediaItem>,
    pub now_ms: u64,
    pub playback_inflight: bool,
    pub next_playback_ms: u64,
    pub search_after_ms: Option<u64>,
    pub artwork_after_ms: u64,
    pub refresh_after_ms: Option<u64>,
    pub hits: Vec<(Rect, Hit)>,
    pub progress_rect: Option<Rect>,
    pub vinyl_size: Option<(u16, u16)>,
    pub desired_vinyl: Option<(u16, u16)>,
    pub spectrum_phase: u32,
}

impl Model {
    pub fn new(
        mut options: RuntimeUiOptions,
        client_id: Option<String>,
        theme_preset: Option<String>,
        custom: Option<CustomTheme>,
    ) -> Self {
        if !options.theme_preset_explicit {
            if let Some(preset) = theme_preset.filter(|preset| theme::is_theme_preset_name(preset))
            {
                options.theme_preset = preset;
            }
        }
        let theme = theme::resolve_app_theme(&options, custom.as_ref());
        let settings_index = theme::PRESETS
            .iter()
            .position(|(name, _, _)| *name == options.theme_preset)
            .unwrap_or(0);
        let known_client = client_id.unwrap_or_default();
        Self {
            auth_input: known_client.clone(),
            client_id: known_client,
            save_client_id: false,
            options,
            theme,
            custom,
            authed: false,
            auth_waiting: false,
            auth_error: None,
            auth_generation: 0,
            page: Page::Player,
            context: ContextTab::Queue,
            focus: FocusTarget::Transport,
            playback: PlaybackController::default(),
            search: SearchState::default(),
            search_input_focused: true,
            queue: QueueState::default(),
            library: LibraryState::default(),
            lyrics_status: LyricsStatus::Idle,
            lyrics_key: None,
            lyrics: None,
            lyrics_offset: None,
            lyrics_generation: 0,
            artwork_url: None,
            artwork_frame: None,
            artwork_message: None,
            frame_index: 0,
            artwork_generation: 0,
            artwork_inflight: false,
            have_artwork_image: false,
            notice: None,
            terminal_focused: true,
            quit: false,
            device_selected: 0,
            settings_index,
            pending_add: None,
            now_ms: 0,
            playback_inflight: false,
            next_playback_ms: 0,
            search_after_ms: None,
            artwork_after_ms: 0,
            refresh_after_ms: None,
            hits: Vec::new(),
            progress_rect: None,
            vinyl_size: None,
            desired_vinyl: None,
            spectrum_phase: 0,
        }
    }

    pub fn layout(&self, width: u16, height: u16) -> LayoutMode {
        resolve_layout_mode(width, height)
    }

    pub fn text_input_focused(&self) -> bool {
        (!self.authed && !self.auth_waiting)
            || (self.authed && self.page == Page::Search && self.search_input_focused)
    }

    pub fn modal_open(&self) -> bool {
        !self.authed || self.auth_waiting || self.page != Page::Player
    }

    pub fn on_key(&mut self, key: &KeyEvent) -> Vec<Effect> {
        if key.kind == KeyEventKind::Release {
            return Vec::new();
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C'))
        {
            self.quit = true;
            return vec![Effect::Quit];
        }
        if !self.authed {
            return self.on_auth_key(key);
        }
        if matches!(key.code, KeyCode::Char('q')) && !key.modifiers.contains(KeyModifiers::CONTROL)
        {
            return match dispatch_global(
                GlobalCommand::Quit,
                self.modal_open(),
                self.text_input_focused(),
            ) {
                Dispatch::Quit => {
                    self.quit = true;
                    vec![Effect::Quit]
                }
                _ => Vec::new(),
            };
        }
        if key.code == KeyCode::Esc {
            return match dispatch_global(
                GlobalCommand::Escape,
                self.modal_open(),
                self.text_input_focused(),
            ) {
                Dispatch::Close => self.close_surface(),
                _ => Vec::new(),
            };
        }
        if self.page == Page::Search && self.search_input_focused {
            return self.on_search_text(key);
        }
        self.on_command_key(key)
    }

    pub fn on_mouse(&mut self, mouse: &MouseEvent) -> Vec<Effect> {
        match mouse.kind {
            MouseEventKind::Down(_) | MouseEventKind::Drag(_) => {}
            MouseEventKind::ScrollUp => return self.move_selection(-1),
            MouseEventKind::ScrollDown => return self.move_selection(1),
            _ => return Vec::new(),
        }
        if matches!(
            mouse.kind,
            MouseEventKind::Down(_) | MouseEventKind::Drag(_)
        ) && self
            .progress_rect
            .is_some_and(|rect| contains(rect, mouse.column, mouse.row))
        {
            return self.seek_progress(mouse.column);
        }
        if !matches!(mouse.kind, MouseEventKind::Down(_)) {
            return Vec::new();
        }
        let Some(hit) = self
            .hits
            .iter()
            .rev()
            .find(|(rect, _)| contains(*rect, mouse.column, mouse.row))
            .map(|(_, hit)| *hit)
        else {
            return Vec::new();
        };
        self.activate(hit)
    }

    pub fn on_tick(&mut self, now_ms: u64) -> Vec<Effect> {
        self.now_ms = now_ms;
        let mut effects = Vec::new();
        if self.authed && !self.playback_inflight && now_ms >= self.next_playback_ms {
            self.playback_inflight = true;
            effects.push(Effect::RefreshPlayback);
        }
        if self.authed
            && self.refresh_after_ms.is_some_and(|due| now_ms >= due)
            && !self.playback_inflight
        {
            self.refresh_after_ms = None;
            self.playback_inflight = true;
            effects.push(Effect::RefreshPlayback);
        }
        if let Some(due) = self.search_after_ms {
            if now_ms >= due {
                self.search_after_ms = None;
                if let Some(effect) = self.start_search(0) {
                    effects.push(effect);
                }
            }
        }
        if self.should_animate_artwork() && now_ms >= self.artwork_after_ms {
            self.frame_index = (self.frame_index + 1) % ROTATION_FRAME_COUNT;
            self.artwork_after_ms = now_ms + self.rotation_interval();
            if let Some(effect) = self.artwork_effect(true) {
                effects.push(effect);
            }
        }
        if self.playing() && self.options.animations && self.terminal_focused {
            self.spectrum_phase = self.spectrum_phase.wrapping_add(1);
        }
        if self.context == ContextTab::Lyrics {
            if let Some(effect) = self.ensure_lyrics() {
                effects.push(effect);
            }
        }
        effects
    }

    pub fn note_artwork_box(&mut self, size: Option<(u16, u16)>) -> Vec<Effect> {
        if size != self.vinyl_size {
            self.vinyl_size = size;
            self.artwork_frame = None;
            self.frame_index = 0;
            self.artwork_generation = self.artwork_generation.wrapping_add(1);
        }
        self.sync_artwork_source();
        if self.artwork_frame.is_none() {
            self.artwork_effect(self.have_artwork_image)
                .into_iter()
                .collect()
        } else {
            Vec::new()
        }
    }

    pub fn on_msg(&mut self, message: Msg) -> Vec<Effect> {
        match message {
            Msg::Playback(result) => {
                self.playback_inflight = false;
                match result {
                    Ok((playback, devices)) => {
                        self.playback.apply_refresh(playback, devices, self.now_ms)
                    }
                    Err(failure) => {
                        if matches!(failure, ApiFailure::ReauthorizationRequired) {
                            self.authed = false;
                            self.auth_error = Some(failure.to_string());
                        } else {
                            self.playback.apply_failure(&failure);
                        }
                    }
                }
                self.notice = self
                    .playback
                    .state
                    .notice
                    .as_ref()
                    .map(|notice| notice.message.clone());
                self.next_playback_ms = self.now_ms.saturating_add(self.playback.poll_delay_ms());
                self.sync_artwork_source();
                let mut effects = Vec::new();
                if self.queue.status != LoadStatus::Idle
                    || self.page == Page::Queue
                    || self.context == ContextTab::Queue
                {
                    effects.push(Effect::RefreshQueue);
                }
                if let Some(effect) = self.artwork_effect(self.have_artwork_image) {
                    effects.push(effect);
                }
                if self.context == ContextTab::Lyrics {
                    if let Some(effect) = self.ensure_lyrics() {
                        effects.push(effect);
                    }
                }
                effects
            }
            Msg::Search { generation, result } => {
                if generation != self.search.generation {
                    return Vec::new();
                }
                match result {
                    Ok(page) => {
                        remember_query(&mut self.search.recent_queries, &self.search.query);
                        self.search.error = None;
                        self.search.selected =
                            self.search.selected.min(page.items.len().saturating_sub(1));
                        self.search.status = page_status(&page);
                        self.search.page = page;
                    }
                    Err(failure) => {
                        self.search.status = LoadStatus::Error;
                        self.search.error = Some(discovery_message(&failure));
                        self.notice = self.search.error.clone();
                    }
                }
                Vec::new()
            }
            Msg::Queue(result) => {
                match result {
                    Ok(snapshot) => {
                        self.queue.error = None;
                        self.queue.selected = self
                            .queue
                            .selected
                            .min(snapshot.items.len().saturating_sub(1));
                        self.queue.status =
                            if snapshot.items.is_empty() && snapshot.currently_playing.is_none() {
                                LoadStatus::Empty
                            } else {
                                LoadStatus::Ready
                            };
                        self.queue.snapshot = snapshot;
                    }
                    Err(failure) => {
                        self.queue.status = LoadStatus::Error;
                        self.queue.error = Some(discovery_message(&failure));
                    }
                }
                Vec::new()
            }
            Msg::Library(result) => {
                match result {
                    Ok((liked, playlists)) => {
                        self.library.error = None;
                        self.library.liked = liked;
                        self.library.playlists = playlists;
                        self.library.status = if self.library.liked.items.is_empty()
                            && self.library.playlists.items.is_empty()
                        {
                            LoadStatus::Empty
                        } else {
                            LoadStatus::Ready
                        };
                    }
                    Err(failure) => {
                        self.library.status = LoadStatus::Error;
                        self.library.error = Some(discovery_message(&failure));
                    }
                }
                Vec::new()
            }
            Msg::PlaylistItems { generation, result } => {
                if generation != self.library.playlist_generation {
                    return Vec::new();
                }
                match result {
                    Ok(page) => {
                        self.library.playlist_status = page_status(&page);
                        self.library.playlist_items = page;
                        self.library.error = None;
                    }
                    Err(failure) => {
                        self.library.playlist_status = LoadStatus::Error;
                        self.library.error = Some(discovery_message(&failure));
                    }
                }
                Vec::new()
            }
            Msg::Action { result, success } => {
                match result {
                    Ok(()) => {
                        self.notice = Some(success.to_owned());
                        self.refresh_after_ms = Some(
                            self.now_ms
                                .saturating_add(PlaybackController::command_refresh_delay_ms()),
                        );
                    }
                    Err(failure) => {
                        if matches!(failure, ApiFailure::ReauthorizationRequired) {
                            self.authed = false;
                        }
                        self.playback.apply_failure(&failure);
                        self.notice = Some(discovery_message(&failure));
                    }
                }
                Vec::new()
            }
            Msg::Lyrics {
                generation,
                key,
                result,
            } => {
                if generation != self.lyrics_generation
                    || self.lyrics_key.as_deref() != Some(key.as_str())
                {
                    return Vec::new();
                }
                self.lyrics = result;
                self.lyrics_status = if self.lyrics.is_some() {
                    LyricsStatus::Ready
                } else {
                    LyricsStatus::Unavailable
                };
                Vec::new()
            }
            Msg::Artwork { generation, frame } => {
                self.artwork_inflight = false;
                if generation != self.artwork_generation {
                    return Vec::new();
                }
                match frame {
                    Ok(frame) => {
                        self.artwork_frame = Some(frame);
                        self.artwork_message = None;
                        self.have_artwork_image = true;
                    }
                    Err(message) => {
                        self.artwork_message = Some(message);
                        self.artwork_frame = None;
                    }
                }
                Vec::new()
            }
            Msg::Auth { generation, result } => {
                if generation != self.auth_generation {
                    return Vec::new();
                }
                self.auth_waiting = false;
                match result {
                    Ok(_) => {
                        self.authed = true;
                        self.auth_error = None;
                        self.page = Page::Player;
                        self.playback_inflight = true;
                        self.notice = None;
                        vec![Effect::RefreshPlayback, Effect::RefreshLibrary]
                    }
                    Err(AuthError::Cancelled) => {
                        self.auth_error = Some("Authorization cancelled.".to_owned());
                        Vec::new()
                    }
                    Err(error) => {
                        self.auth_error = Some(error.to_string());
                        Vec::new()
                    }
                }
            }
        }
    }

    fn on_auth_key(&mut self, key: &KeyEvent) -> Vec<Effect> {
        if key.code == KeyCode::Esc && self.auth_waiting {
            self.auth_generation = self.auth_generation.wrapping_add(1);
            self.auth_waiting = false;
            self.auth_error = Some("Authorization cancelled.".to_owned());
            return Vec::new();
        }
        if self.auth_waiting {
            return Vec::new();
        }
        match key.code {
            KeyCode::Char(character)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                if self.auth_input.len() < 128 {
                    self.auth_input.push(character);
                }
                self.auth_error = None;
            }
            KeyCode::Backspace => {
                self.auth_input.pop();
            }
            KeyCode::Enter => return self.submit_auth(),
            _ => {}
        }
        Vec::new()
    }

    fn submit_auth(&mut self) -> Vec<Effect> {
        let client_id = self.auth_input.trim().to_owned();
        if let Err(error) = crate::config::validate_spotify_client_id(&client_id) {
            self.auth_error = Some(error.0);
            return Vec::new();
        }
        self.client_id = client_id.clone();
        self.save_client_id = true;
        self.auth_waiting = true;
        self.auth_error = None;
        self.auth_generation = self.auth_generation.wrapping_add(1);
        vec![Effect::Authorize {
            generation: self.auth_generation,
            client_id,
        }]
    }

    fn close_surface(&mut self) -> Vec<Effect> {
        if self.page == Page::Library && self.library.active_playlist.is_some() {
            self.library.active_playlist = None;
            self.library.selected = 0;
            return Vec::new();
        }
        if self.page == Page::Search && self.search_input_focused {
            self.search_input_focused = false;
        }
        self.page = Page::Player;
        self.pending_add = None;
        Vec::new()
    }

    fn on_search_text(&mut self, key: &KeyEvent) -> Vec<Effect> {
        match key.code {
            KeyCode::Char(character)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                if self.search.query.len() < 200 {
                    self.search.query.push(character);
                    self.schedule_search();
                }
            }
            KeyCode::Backspace => {
                self.search.query.pop();
                self.schedule_search();
            }
            KeyCode::Down | KeyCode::Enter => self.search_input_focused = false,
            _ => {}
        }
        Vec::new()
    }

    fn schedule_search(&mut self) {
        self.search.generation = self.search.generation.wrapping_add(1);
        self.search.selected = 0;
        if self.search.query.trim().is_empty() {
            self.search.status = LoadStatus::Idle;
            self.search.page = Paged::default();
            self.search.error = None;
            self.search_after_ms = None;
            return;
        }
        self.search.status = LoadStatus::Loading;
        self.search_after_ms = Some(self.now_ms.saturating_add(300));
    }

    fn start_search(&mut self, offset: u32) -> Option<Effect> {
        let query = self.search.query.trim().to_owned();
        if query.is_empty() {
            return None;
        }
        self.search.status = LoadStatus::Loading;
        Some(Effect::Search {
            generation: self.search.generation,
            query,
            offset,
        })
    }

    fn on_command_key(&mut self, key: &KeyEvent) -> Vec<Effect> {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        if self.page == Page::Player {
            if let Some(effect) = self.player_key(key, shift) {
                return effect;
            }
        }
        match (self.page, key.code, shift) {
            (_, KeyCode::Char('/'), false) => self.open(Page::Search),
            (_, KeyCode::Char('g'), false) => self.open(Page::Browse),
            (_, KeyCode::Char('u'), false) => self.open(Page::Queue),
            (_, KeyCode::Char('b'), false) => self.open(Page::Library),
            (_, KeyCode::Char('d'), false) => self.open(Page::Devices),
            (_, KeyCode::Char(','), false) => self.open(Page::Settings),
            (_, KeyCode::Char('?'), false) => self.open(Page::Help),
            (Page::Search, KeyCode::Up | KeyCode::Char('k'), false) => self.move_selection(-1),
            (Page::Search, KeyCode::Down | KeyCode::Char('j'), false) => self.move_selection(1),
            (Page::Search, KeyCode::PageUp, false) => self.page_list(-1),
            (Page::Search, KeyCode::PageDown, false) => self.page_list(1),
            (Page::Search, KeyCode::Enter, false) => self.activate_row(true),
            (Page::Search, KeyCode::Char('a'), false) => self.queue_selected(),
            (Page::Search, KeyCode::Char('f'), false) => self.save_selected(),
            (Page::Search, KeyCode::Char('v'), false) => self.begin_playlist_add(),
            (Page::Search, KeyCode::Char('o'), false) => self.open_selected(),
            (Page::Queue, KeyCode::Up | KeyCode::Char('k'), false) => self.move_selection(-1),
            (Page::Queue, KeyCode::Down | KeyCode::Char('j'), false) => self.move_selection(1),
            (Page::Queue, KeyCode::Enter, false) => self.activate_row(true),
            (Page::Devices, KeyCode::Up | KeyCode::Char('k'), false) => self.move_selection(-1),
            (Page::Devices, KeyCode::Down | KeyCode::Char('j'), false) => self.move_selection(1),
            (Page::Devices, KeyCode::Enter, true) => self.transfer_selected(true),
            (Page::Devices, KeyCode::Enter, false) => self.transfer_selected(false),
            (Page::Library, KeyCode::Up | KeyCode::Char('k'), false) => self.move_selection(-1),
            (Page::Library, KeyCode::Down | KeyCode::Char('j'), false) => self.move_selection(1),
            (Page::Library, KeyCode::Left | KeyCode::Char('h'), false) => self.library_section(-1),
            (Page::Library, KeyCode::Right | KeyCode::Char('l'), false) => self.library_section(1),
            (Page::Library, KeyCode::Enter, false) => self.library_select(),
            (Page::Library, KeyCode::Char('p'), false) => self.activate_row(true),
            (Page::Library, KeyCode::Char('a'), false) => self.queue_selected(),
            (Page::Library, KeyCode::Char('f'), false) => self.save_selected(),
            (Page::Library, KeyCode::Backspace, false) => self.library_back(),
            (Page::Library, KeyCode::Char('R'), true)
            | (Page::Library, KeyCode::Char('r'), true) => self.reauthorize(),
            (Page::Library, KeyCode::PageUp, false) => self.page_list(-1),
            (Page::Library, KeyCode::PageDown, false) => self.page_list(1),
            (Page::Settings, KeyCode::Up | KeyCode::Char('k'), false) => {
                self.settings_index = self.settings_index.saturating_sub(1);
                self.preview_theme();
                Vec::new()
            }
            (Page::Settings, KeyCode::Down | KeyCode::Char('j'), false) => {
                self.settings_index =
                    (self.settings_index + 1).min(theme::PRESETS.len().saturating_sub(1));
                self.preview_theme();
                Vec::new()
            }
            (Page::Settings, KeyCode::Enter, false) => {
                let name = theme::PRESETS[self.settings_index].0.to_owned();
                self.options.theme_preset = name.clone();
                self.theme = theme::resolve_app_theme(&self.options, self.custom.as_ref());
                vec![Effect::SaveTheme(name)]
            }
            (Page::Browse, KeyCode::Enter, false) => self.open(Page::Search),
            _ => Vec::new(),
        }
    }

    fn player_key(&mut self, key: &KeyEvent, shift: bool) -> Option<Vec<Effect>> {
        let command = match (key.code, shift) {
            (KeyCode::Char(' '), false) => self.playback.toggle(self.now_ms),
            (KeyCode::Char('n'), false) => self.playback.skip_next(),
            (KeyCode::Char('p'), false) => self.playback.previous(),
            (KeyCode::Char('h') | KeyCode::Left, false) => {
                self.playback.seek_by(-SEEK_SMALL_MS, self.now_ms)
            }
            (KeyCode::Char('l') | KeyCode::Right, false) => {
                self.playback.seek_by(SEEK_SMALL_MS, self.now_ms)
            }
            (KeyCode::Char('H') | KeyCode::Char('h'), true) => {
                self.playback.seek_by(-SEEK_LARGE_MS, self.now_ms)
            }
            (KeyCode::Char('L') | KeyCode::Char('l'), true) => {
                self.playback.seek_by(SEEK_LARGE_MS, self.now_ms)
            }
            (KeyCode::Char('+') | KeyCode::Char('='), false) => {
                self.playback.adjust_volume(VOLUME_STEP)
            }
            (KeyCode::Char('-'), false) => self.playback.adjust_volume(-VOLUME_STEP),
            (KeyCode::Char('m'), false) => self.playback.toggle_mute(),
            (KeyCode::Char('s'), false) => self.playback.toggle_shuffle(),
            (KeyCode::Char('r'), false) => self.playback.cycle_repeat(),
            (KeyCode::Char('y'), false) => {
                self.context = if self.context == ContextTab::Lyrics {
                    ContextTab::Queue
                } else {
                    ContextTab::Lyrics
                };
                self.lyrics_offset = None;
                return Some(self.ensure_lyrics().into_iter().collect());
            }
            (KeyCode::Char('i'), false) => {
                self.context = ContextTab::Info;
                return Some(Vec::new());
            }
            (KeyCode::Tab, false) => {
                self.focus = self.focus.cycle(false);
                return Some(Vec::new());
            }
            (KeyCode::BackTab, _) => {
                self.focus = self.focus.cycle(true);
                return Some(Vec::new());
            }
            (KeyCode::Up | KeyCode::Char('k'), false) if self.context == ContextTab::Lyrics => {
                self.scroll_lyrics(-1);
                return Some(Vec::new());
            }
            (KeyCode::Down | KeyCode::Char('j'), false) if self.context == ContextTab::Lyrics => {
                self.scroll_lyrics(1);
                return Some(Vec::new());
            }
            _ => return None,
        };
        Some(self.playback_effect(command))
    }

    fn playback_effect(&mut self, command: Option<PlaybackCommand>) -> Vec<Effect> {
        self.sync_notice();
        command.map(Effect::Playback).into_iter().collect()
    }

    fn sync_notice(&mut self) {
        if let Some(notice) = &self.playback.state.notice {
            self.notice = Some(notice.message.clone());
        }
    }

    fn open(&mut self, page: Page) -> Vec<Effect> {
        self.page = page;
        let mut effects = Vec::new();
        match page {
            Page::Search => self.search_input_focused = true,
            Page::Queue => effects.push(Effect::RefreshQueue),
            Page::Library if self.library.status == LoadStatus::Idle => {
                self.library.status = LoadStatus::Loading;
                effects.push(Effect::RefreshLibrary);
            }
            Page::Devices => {}
            _ => {}
        }
        effects
    }

    fn move_selection(&mut self, delta: i32) -> Vec<Effect> {
        let length = self.current_len();
        if length == 0 {
            return Vec::new();
        }
        let selected = self.selected_index();
        let next = if delta < 0 {
            selected.saturating_sub(1)
        } else {
            (selected + 1).min(length - 1)
        };
        self.set_selected(next);
        Vec::new()
    }

    fn page_list(&mut self, direction: i32) -> Vec<Effect> {
        match self.page {
            Page::Search => {
                let Some(offset) = next_offset(&self.search.page, direction) else {
                    return Vec::new();
                };
                self.search.generation = self.search.generation.wrapping_add(1);
                self.start_search(offset).into_iter().collect()
            }
            Page::Library => {
                if self.library.active_playlist.is_some() {
                    let Some(offset) = next_offset(&self.library.playlist_items, direction) else {
                        return Vec::new();
                    };
                    return self.load_active_playlist(offset).into_iter().collect();
                }
                match self.library.section {
                    LibrarySection::Liked => {
                        let Some(offset) = next_offset(&self.library.liked, direction) else {
                            return Vec::new();
                        };
                        self.library.liked.offset = offset;
                    }
                    LibrarySection::Playlists => {
                        let Some(offset) = next_offset(&self.library.playlists, direction) else {
                            return Vec::new();
                        };
                        self.library.playlists.offset = offset;
                    }
                }
                vec![Effect::RefreshLibrary]
            }
            _ => Vec::new(),
        }
    }

    fn activate(&mut self, hit: Hit) -> Vec<Effect> {
        match hit {
            Hit::Nav(page) => self.open(page),
            Hit::Settings => self.open(Page::Settings),
            Hit::Help => self.open(Page::Help),
            Hit::Context(tab) => {
                self.context = tab;
                if tab == ContextTab::Lyrics {
                    self.ensure_lyrics().into_iter().collect()
                } else if tab == ContextTab::Queue {
                    vec![Effect::RefreshQueue]
                } else {
                    Vec::new()
                }
            }
            Hit::Toggle => {
                let command = self.playback.toggle(self.now_ms);
                self.playback_effect(command)
            }
            Hit::Previous => {
                let command = self.playback.previous();
                self.playback_effect(command)
            }
            Hit::NextTrack => {
                let command = self.playback.skip_next();
                self.playback_effect(command)
            }
            Hit::Shuffle => {
                let command = self.playback.toggle_shuffle();
                self.playback_effect(command)
            }
            Hit::Repeat => {
                let command = self.playback.cycle_repeat();
                self.playback_effect(command)
            }
            Hit::VolumeUp => {
                let command = self.playback.adjust_volume(VOLUME_STEP);
                self.playback_effect(command)
            }
            Hit::VolumeDown => {
                let command = self.playback.adjust_volume(-VOLUME_STEP);
                self.playback_effect(command)
            }
            Hit::Mute => {
                let command = self.playback.toggle_mute();
                self.playback_effect(command)
            }
            Hit::Progress => Vec::new(),
            Hit::Row(index) => {
                self.set_selected(index);
                self.activate_row(true)
            }
            Hit::AuthSubmit => {
                if !self.authed {
                    self.submit_auth()
                } else {
                    Vec::new()
                }
            }
        }
    }

    fn seek_progress(&mut self, column: u16) -> Vec<Effect> {
        let Some(rect) = self.progress_rect else {
            return Vec::new();
        };
        let duration = self
            .playback
            .state
            .playback
            .as_ref()
            .and_then(|playback| playback.item.as_ref())
            .map(|item| item.duration_ms)
            .unwrap_or(0);
        if rect.width == 0 || duration == 0 {
            return Vec::new();
        }
        let ratio =
            (f64::from(column.saturating_sub(rect.x)) / f64::from(rect.width)).clamp(0.0, 1.0);
        let position = (ratio * f64::from(duration)).round() as i64;
        let command = self.playback.seek_to(position, self.now_ms);
        self.playback_effect(command)
    }

    fn activate_row(&mut self, play: bool) -> Vec<Effect> {
        if self.page == Page::Library {
            if let Some(playlist) = self.library.active_playlist.clone() {
                if play {
                    return self.play_library_track(Some(playlist));
                }
            } else if self.library.section == LibrarySection::Playlists {
                return self.library_select();
            } else if play {
                return self.play_library_track(None);
            }
        }
        if self.page == Page::Queue {
            let Some(item) = self.queue.snapshot.items.get(self.queue.selected).cloned() else {
                return Vec::new();
            };
            return self.play_item(&item);
        }
        if self.page == Page::Search {
            let Some(item) = self.search.page.items.get(self.search.selected).cloned() else {
                return Vec::new();
            };
            if play {
                return self.play_item(&item);
            }
        }
        Vec::new()
    }

    fn library_select(&mut self) -> Vec<Effect> {
        if self.pending_add.is_some()
            && self.library.section == LibrarySection::Playlists
            && self.library.active_playlist.is_none()
        {
            let Some(playlist) = self
                .library
                .playlists
                .items
                .get(self.library.selected)
                .cloned()
            else {
                return Vec::new();
            };
            let Some(item) = self.pending_add.clone() else {
                return Vec::new();
            };
            let Some(uri) = item.uri.clone() else {
                self.notice = Some("That item has no Spotify URI.".to_owned());
                return Vec::new();
            };
            self.pending_add = None;
            return vec![Effect::AddToPlaylist {
                playlist: playlist.id,
                uri,
            }];
        }
        if self.library.active_playlist.is_some() || self.library.section == LibrarySection::Liked {
            return self.play_library_track(self.library.active_playlist.clone());
        }
        let Some(playlist) = self
            .library
            .playlists
            .items
            .get(self.library.selected)
            .cloned()
        else {
            return Vec::new();
        };
        self.library.active_playlist = Some(playlist);
        self.library.selected = 0;
        self.load_active_playlist(0).into_iter().collect()
    }

    fn library_back(&mut self) -> Vec<Effect> {
        if self.library.active_playlist.is_some() {
            self.library.active_playlist = None;
            self.library.selected = 0;
        }
        Vec::new()
    }

    fn library_section(&mut self, direction: i32) -> Vec<Effect> {
        self.library.active_playlist = None;
        self.library.section = match (self.library.section, direction < 0) {
            (LibrarySection::Playlists, true) | (LibrarySection::Liked, false) => {
                if direction < 0 {
                    LibrarySection::Liked
                } else {
                    LibrarySection::Playlists
                }
            }
            (current, _) => current,
        };
        self.library.selected = 0;
        Vec::new()
    }

    fn play_library_track(&mut self, playlist: Option<PlaylistSummary>) -> Vec<Effect> {
        if let Some(playlist) = playlist {
            let offset = self
                .library
                .playlist_items
                .items
                .get(self.library.selected)
                .and_then(|item| item.uri.clone());
            return vec![Effect::PlayContext {
                context: playlist.uri,
                offset,
                device: self.device_id(),
            }];
        }
        let Some(item) = self.library.liked.items.get(self.library.selected).cloned() else {
            return Vec::new();
        };
        self.play_item(&item)
    }

    fn play_item(&mut self, item: &MediaItem) -> Vec<Effect> {
        let Some(uri) = item.uri.clone() else {
            self.notice = Some("That item has no Spotify URI.".to_owned());
            return Vec::new();
        };
        vec![Effect::PlayUris {
            uris: vec![uri],
            device: self.device_id(),
        }]
    }

    fn queue_selected(&mut self) -> Vec<Effect> {
        let Some(item) = self.selected_media() else {
            return Vec::new();
        };
        let Some(uri) = item.uri else {
            self.notice = Some("That item has no Spotify URI.".to_owned());
            return Vec::new();
        };
        vec![Effect::QueueUri {
            uri,
            device: self.device_id(),
        }]
    }

    fn save_selected(&mut self) -> Vec<Effect> {
        let Some(uri) = self.selected_media().and_then(|item| item.uri) else {
            return Vec::new();
        };
        vec![Effect::SaveUri(uri)]
    }

    fn open_selected(&mut self) -> Vec<Effect> {
        let Some(url) = self.selected_media().and_then(|item| item.open_url()) else {
            return Vec::new();
        };
        vec![Effect::OpenUrl(url)]
    }

    fn begin_playlist_add(&mut self) -> Vec<Effect> {
        let Some(item) = self.search.page.items.get(self.search.selected).cloned() else {
            return Vec::new();
        };
        self.pending_add = Some(item);
        self.library.section = LibrarySection::Playlists;
        self.library.active_playlist = None;
        self.notice = Some("Choose a playlist and press Enter to add the track.".to_owned());
        let mut effects = self.open(Page::Library);
        if self.library.status == LoadStatus::Idle {
            effects.push(Effect::RefreshLibrary);
        }
        effects
    }

    fn transfer_selected(&mut self, play: bool) -> Vec<Effect> {
        let Some(device_id) = self
            .playback
            .state
            .devices
            .get(self.device_selected)
            .and_then(|device| device.id.clone())
        else {
            self.notice = Some("That Spotify device is no longer available.".to_owned());
            return Vec::new();
        };
        let command = self.playback.transfer_to(&device_id, play);
        self.playback_effect(command)
    }

    fn reauthorize(&mut self) -> Vec<Effect> {
        self.authed = false;
        self.auth_waiting = true;
        self.auth_generation = self.auth_generation.wrapping_add(1);
        vec![Effect::Authorize {
            generation: self.auth_generation,
            client_id: self.client_id.clone(),
        }]
    }

    fn selected_media(&self) -> Option<MediaItem> {
        match self.page {
            Page::Search => self.search.page.items.get(self.search.selected).cloned(),
            Page::Queue => self.queue.snapshot.items.get(self.queue.selected).cloned(),
            Page::Library if self.library.active_playlist.is_some() => self
                .library
                .playlist_items
                .items
                .get(self.library.selected)
                .cloned(),
            Page::Library if self.library.section == LibrarySection::Liked => {
                self.library.liked.items.get(self.library.selected).cloned()
            }
            _ => None,
        }
    }

    fn current_len(&self) -> usize {
        match self.page {
            Page::Search => self.search.page.items.len(),
            Page::Queue => self.queue.snapshot.items.len(),
            Page::Devices => self.playback.state.devices.len(),
            Page::Library if self.library.active_playlist.is_some() => {
                self.library.playlist_items.items.len()
            }
            Page::Library if self.library.section == LibrarySection::Playlists => {
                self.library.playlists.items.len()
            }
            Page::Library => self.library.liked.items.len(),
            _ => 0,
        }
    }

    fn selected_index(&self) -> usize {
        match self.page {
            Page::Search => self.search.selected,
            Page::Queue => self.queue.selected,
            Page::Devices => self.device_selected,
            _ => self.library.selected,
        }
    }

    fn set_selected(&mut self, index: usize) {
        match self.page {
            Page::Search => self.search.selected = index,
            Page::Queue => self.queue.selected = index,
            Page::Devices => self.device_selected = index,
            _ => self.library.selected = index,
        }
    }

    fn load_active_playlist(&mut self, offset: u32) -> Option<Effect> {
        let id = self.library.active_playlist.as_ref()?.id.clone();
        self.library.playlist_generation = self.library.playlist_generation.wrapping_add(1);
        self.library.playlist_status = LoadStatus::Loading;
        Some(Effect::LoadPlaylist {
            generation: self.library.playlist_generation,
            id,
            offset,
        })
    }

    fn device_id(&self) -> Option<String> {
        self.playback
            .state
            .playback
            .as_ref()
            .and_then(|playback| playback.device.id.clone())
            .or_else(|| {
                self.playback
                    .state
                    .devices
                    .iter()
                    .find(|device| device.is_active)
                    .and_then(|device| device.id.clone())
            })
    }

    fn preview_theme(&mut self) {
        self.options.theme_preset = theme::PRESETS[self.settings_index].0.to_owned();
        self.theme = theme::resolve_app_theme(&self.options, self.custom.as_ref());
    }

    fn playing(&self) -> bool {
        self.playback
            .state
            .playback
            .as_ref()
            .is_some_and(|playback| playback.is_playing)
    }

    fn should_animate_artwork(&self) -> bool {
        self.options.animations
            && self.options.album_art
            && self.terminal_focused
            && self.playing()
            && self.have_artwork_image
            && self.artwork_frame.is_some()
    }

    fn rotation_interval(&self) -> u64 {
        if self.vinyl_size.is_some_and(|(_, height)| height <= 3) {
            ROTATION_INTERVAL_MS * 2
        } else {
            ROTATION_INTERVAL_MS
        }
    }

    fn sync_artwork_source(&mut self) {
        if !self.options.album_art {
            self.artwork_url = None;
            self.artwork_frame = None;
            return;
        }
        let url = self
            .playback
            .state
            .playback
            .as_ref()
            .and_then(|playback| playback.item.as_ref())
            .and_then(|item| item.image_url.clone());
        if url != self.artwork_url {
            self.artwork_url = url;
            self.artwork_frame = None;
            self.have_artwork_image = false;
            self.frame_index = 0;
            self.artwork_generation = self.artwork_generation.wrapping_add(1);
            self.artwork_message = if self.artwork_url.is_none() {
                Some("Spotify did not provide artwork for this item.".to_owned())
            } else {
                None
            };
        }
    }

    fn artwork_effect(&mut self, reuse_image: bool) -> Option<Effect> {
        if self.artwork_inflight || !self.options.album_art {
            return None;
        }
        let (width, height) = self
            .vinyl_size
            .filter(|(width, height)| *width > 0 && *height > 0)?;
        let url = self.artwork_url.clone()?;
        self.artwork_inflight = true;
        Some(Effect::LoadArtwork {
            generation: self.artwork_generation,
            url,
            width,
            height,
            angle: rotation_angle(self.frame_index),
            reuse_image: reuse_image && self.have_artwork_image,
        })
    }

    fn ensure_lyrics(&mut self) -> Option<Effect> {
        let item = self
            .playback
            .state
            .playback
            .as_ref()
            .and_then(|playback| playback.item.as_ref());
        let Some(track) = item.and_then(LyricsTrackIdentity::from_item) else {
            self.lyrics_status = LyricsStatus::Idle;
            self.lyrics = None;
            self.lyrics_key = None;
            return None;
        };
        let key = lyrics_cache_key(&track);
        if self.lyrics_key.as_deref() == Some(key.as_str())
            && self.lyrics_status != LyricsStatus::Idle
        {
            return None;
        }
        self.lyrics_key = Some(key);
        self.lyrics_status = LyricsStatus::Loading;
        self.lyrics = None;
        self.lyrics_generation = self.lyrics_generation.wrapping_add(1);
        Some(Effect::LoadLyrics {
            generation: self.lyrics_generation,
            track,
        })
    }

    fn scroll_lyrics(&mut self, delta: i32) {
        let base = self.lyrics_offset.unwrap_or(0);
        self.lyrics_offset = Some(base + delta);
    }

    pub fn progress_ms(&self) -> u32 {
        self.playback
            .state
            .progress
            .as_ref()
            .map(|anchor| get_interpolated_progress_ms(anchor, self.now_ms))
            .or_else(|| {
                self.playback
                    .state
                    .playback
                    .as_ref()
                    .map(|playback| playback.progress_ms)
            })
            .unwrap_or(0)
    }
}

fn contains(rect: Rect, column: u16, row: u16) -> bool {
    column >= rect.x
        && row >= rect.y
        && column < rect.x.saturating_add(rect.width)
        && row < rect.y.saturating_add(rect.height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn quit_is_available_on_the_player_and_blocked_in_search() {
        let mut model = Model::new(
            RuntimeUiOptions::default(),
            Some("abcdefghij".to_owned()),
            None,
            None,
        );
        model.authed = true;
        let quit = model.on_key(&key(KeyCode::Char('q')));
        assert!(matches!(quit.as_slice(), [Effect::Quit]));
        model.quit = false;
        model.page = Page::Search;
        model.search_input_focused = true;
        assert!(model.on_key(&key(KeyCode::Char('q'))).is_empty());
        let closed = model.on_key(&key(KeyCode::Esc));
        assert!(closed.is_empty());
        assert_eq!(model.page, Page::Player);
    }
}
