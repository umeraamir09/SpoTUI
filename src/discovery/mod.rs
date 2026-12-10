#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Track,
    Episode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaItem {
    pub kind: MediaKind,
    pub id: Option<String>,
    pub uri: Option<String>,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration_ms: u32,
    pub explicit: bool,
    pub is_local: bool,
    pub is_playable: bool,
    pub spotify_url: Option<String>,
}

impl MediaItem {
    pub fn artist_line(&self) -> String {
        if self.artists.is_empty() {
            String::new()
        } else {
            self.artists.join(", ")
        }
    }

    pub fn open_url(&self) -> Option<String> {
        if let Some(url) = &self.spotify_url {
            return Some(url.clone());
        }
        self.id.as_ref().map(|id| match self.kind {
            MediaKind::Track => format!("https://open.spotify.com/track/{id}"),
            MediaKind::Episode => format!("https://open.spotify.com/episode/{id}"),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paged<T> {
    pub items: Vec<T>,
    pub limit: u32,
    pub offset: u32,
    pub total: u32,
    pub has_next: bool,
    pub has_previous: bool,
}

impl<T> Default for Paged<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            limit: 0,
            offset: 0,
            total: 0,
            has_next: false,
            has_previous: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QueueSnapshot {
    pub currently_playing: Option<MediaItem>,
    pub items: Vec<MediaItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistSummary {
    pub id: String,
    pub uri: String,
    pub name: String,
    pub owner: String,
    pub total_items: u32,
    pub is_public: Option<bool>,
    pub spotify_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadStatus {
    Idle,
    Loading,
    Ready,
    Empty,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchState {
    pub query: String,
    pub status: LoadStatus,
    pub page: Paged<MediaItem>,
    pub recent_queries: Vec<String>,
    pub error: Option<String>,
    pub selected: usize,
    pub generation: u64,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            query: String::new(),
            status: LoadStatus::Idle,
            page: Paged::default(),
            recent_queries: Vec::new(),
            error: None,
            selected: 0,
            generation: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueState {
    pub status: LoadStatus,
    pub snapshot: QueueSnapshot,
    pub error: Option<String>,
    pub selected: usize,
}

impl Default for QueueState {
    fn default() -> Self {
        Self {
            status: LoadStatus::Idle,
            snapshot: QueueSnapshot::default(),
            error: None,
            selected: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibrarySection {
    Liked,
    Playlists,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryState {
    pub status: LoadStatus,
    pub liked: Paged<MediaItem>,
    pub playlists: Paged<PlaylistSummary>,
    pub active_playlist: Option<PlaylistSummary>,
    pub playlist_items: Paged<MediaItem>,
    pub playlist_status: LoadStatus,
    pub error: Option<String>,
    pub section: LibrarySection,
    pub selected: usize,
    pub playlist_generation: u64,
}

impl Default for LibraryState {
    fn default() -> Self {
        Self {
            status: LoadStatus::Idle,
            liked: Paged::default(),
            playlists: Paged::default(),
            active_playlist: None,
            playlist_items: Paged::default(),
            playlist_status: LoadStatus::Idle,
            error: None,
            section: LibrarySection::Liked,
            selected: 0,
            playlist_generation: 0,
        }
    }
}

pub fn page_status<T>(page: &Paged<T>) -> LoadStatus {
    if page.items.is_empty() {
        LoadStatus::Empty
    } else {
        LoadStatus::Ready
    }
}

pub fn remember_query(recent: &mut Vec<String>, query: &str) {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return;
    }
    recent.retain(|existing| existing != trimmed);
    recent.insert(0, trimmed.to_owned());
    recent.truncate(8);
}

pub fn next_offset(page: &Paged<impl Sized>, direction: i32) -> Option<u32> {
    let limit = page.limit.max(1);
    if direction < 0 {
        if page.has_previous {
            Some(page.offset.saturating_sub(limit))
        } else {
            None
        }
    } else if page.has_next {
        Some(page.offset.saturating_add(limit))
    } else {
        None
    }
}
