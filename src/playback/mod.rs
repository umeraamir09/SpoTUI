use crate::api_error::{playback_notice, ApiFailure};

pub const SEEK_SMALL_MS: i64 = 5_000;
pub const SEEK_LARGE_MS: i64 = 30_000;
pub const VOLUME_STEP: i32 = 5;
const CORRECTION_DURATION_MS: u64 = 500;
const COMMAND_REFRESH_DELAY_MS: u64 = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatState {
    Off,
    Context,
    Track,
}

impl RepeatState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Context => "context",
            Self::Track => "track",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Off),
            "context" => Some(Self::Context),
            "track" => Some(Self::Track),
            _ => None,
        }
    }
}

pub fn cycle_repeat_state(current: RepeatState) -> RepeatState {
    match current {
        RepeatState::Off => RepeatState::Context,
        RepeatState::Context => RepeatState::Track,
        RepeatState::Track => RepeatState::Off,
    }
}

pub fn resolve_mute_toggle(current_volume: u8, remembered_volume: u8) -> (u8, u8) {
    if current_volume > 0 {
        (0, current_volume)
    } else {
        let restored = remembered_volume.max(1);
        (restored, restored)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollingPlaybackState {
    Playing,
    Paused,
    Inactive,
}

pub fn poll_interval_ms(state: PollingPlaybackState, terminal_focused: bool) -> u64 {
    match state {
        PollingPlaybackState::Playing => {
            if terminal_focused {
                3_000
            } else {
                8_000
            }
        }
        PollingPlaybackState::Paused => 9_000,
        PollingPlaybackState::Inactive => 15_000,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackItem {
    pub kind: ItemKind,
    pub id: Option<String>,
    pub uri: Option<String>,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration_ms: u32,
    pub image_url: Option<String>,
    pub is_local: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Track,
    Episode,
}

impl ItemKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Episode => "episode",
        }
    }
}

impl PlaybackItem {
    pub fn key(&self) -> String {
        let identity = self
            .id
            .as_deref()
            .or(self.uri.as_deref())
            .unwrap_or(self.title.as_str());
        format!("{}:{identity}", self.kind.as_str())
    }

    pub fn artist_line(&self) -> String {
        if self.artists.is_empty() {
            self.album.clone().unwrap_or_default()
        } else {
            self.artists.join(", ")
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackDevice {
    pub id: Option<String>,
    pub is_active: bool,
    pub is_private_session: bool,
    pub is_restricted: bool,
    pub name: String,
    pub device_type: String,
    pub volume_percent: Option<u8>,
    pub supports_volume: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackSnapshot {
    pub device: PlaybackDevice,
    pub repeat_state: RepeatState,
    pub shuffle_state: bool,
    pub timestamp: u64,
    pub progress_ms: u32,
    pub is_playing: bool,
    pub item: Option<PlaybackItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackStatus {
    Idle,
    Loading,
    Ready,
    NoDevice,
    NothingPlaying,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackNotice {
    pub kind: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressAnchor {
    pub item_key: String,
    pub reported_progress_ms: u32,
    pub duration_ms: u32,
    pub received_at_ms: u64,
    pub is_playing: bool,
    pub correction_from_ms: i64,
    pub correction_started_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressReport {
    pub item_key: String,
    pub progress_ms: u32,
    pub duration_ms: u32,
    pub is_playing: bool,
}

pub fn get_interpolated_progress_ms(anchor: &ProgressAnchor, now_ms: u64) -> u32 {
    let elapsed_ms = if anchor.is_playing {
        now_ms.saturating_sub(anchor.received_at_ms)
    } else {
        0
    };
    let correction_elapsed = now_ms.saturating_sub(anchor.correction_started_at_ms);
    let correction_ratio =
        (correction_elapsed as f64 / CORRECTION_DURATION_MS as f64).clamp(0.0, 1.0);
    let correction_ms = anchor.correction_from_ms as f64 * (1.0 - correction_ratio);
    clamp_progress(
        anchor.reported_progress_ms as f64 + elapsed_ms as f64 + correction_ms,
        anchor.duration_ms,
    )
}

pub fn reconcile_progress_anchor(
    previous: Option<&ProgressAnchor>,
    report: &ProgressReport,
    received_at_ms: u64,
) -> ProgressAnchor {
    let matching = previous.is_some_and(|previous| previous.item_key == report.item_key);
    let visible_previous = if matching {
        get_interpolated_progress_ms(previous.unwrap(), received_at_ms)
    } else {
        report.progress_ms
    };
    ProgressAnchor {
        item_key: report.item_key.clone(),
        reported_progress_ms: clamp_progress(report.progress_ms as f64, report.duration_ms),
        duration_ms: report.duration_ms,
        received_at_ms,
        is_playing: report.is_playing,
        correction_from_ms: visible_previous as i64 - report.progress_ms as i64,
        correction_started_at_ms: received_at_ms,
    }
}

fn clamp_progress(value: f64, duration_ms: u32) -> u32 {
    let rounded = value.round().max(0.0) as u64;
    rounded.min(u64::from(duration_ms)) as u32
}

pub fn format_duration(milliseconds: u32) -> String {
    let total_seconds = milliseconds / 1_000;
    let minutes = total_seconds / 60;
    let seconds = total_seconds % 60;
    format!("{minutes}:{seconds:02}")
}

pub fn progress_bar(
    progress_ms: u32,
    duration_ms: u32,
    width: usize,
    complete: &str,
    remaining: &str,
) -> String {
    let safe_width = width.max(1);
    let ratio = if duration_ms == 0 {
        0.0
    } else {
        (f64::from(progress_ms) / f64::from(duration_ms)).clamp(0.0, 1.0)
    };
    let completed = (ratio * safe_width as f64).round() as usize;
    let completed = completed.min(safe_width);
    format!(
        "{}{}",
        complete.repeat(completed),
        remaining.repeat(safe_width - completed)
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackCommand {
    Play(Option<String>),
    Pause(Option<String>),
    Next(Option<String>),
    Previous(Option<String>),
    Seek {
        position_ms: u32,
        device_id: Option<String>,
    },
    Volume {
        percent: u8,
        device_id: Option<String>,
    },
    Shuffle {
        enabled: bool,
        device_id: Option<String>,
    },
    Repeat {
        state: RepeatState,
        device_id: Option<String>,
    },
    Transfer {
        device_id: String,
        play: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackViewState {
    pub status: PlaybackStatus,
    pub playback: Option<PlaybackSnapshot>,
    pub devices: Vec<PlaybackDevice>,
    pub progress: Option<ProgressAnchor>,
    pub stale: bool,
    pub notice: Option<PlaybackNotice>,
}

impl Default for PlaybackViewState {
    fn default() -> Self {
        Self {
            status: PlaybackStatus::Idle,
            playback: None,
            devices: Vec::new(),
            progress: None,
            stale: false,
            notice: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlaybackController {
    pub state: PlaybackViewState,
    pub terminal_focused: bool,
    remembered_volume: u8,
}

impl Default for PlaybackController {
    fn default() -> Self {
        Self {
            state: PlaybackViewState::default(),
            terminal_focused: true,
            remembered_volume: 50,
        }
    }
}

impl PlaybackController {
    pub fn polling_state(&self) -> PollingPlaybackState {
        match self.state.playback.as_ref() {
            Some(playback) if playback.is_playing => PollingPlaybackState::Playing,
            Some(_) => PollingPlaybackState::Paused,
            None => PollingPlaybackState::Inactive,
        }
    }

    pub fn poll_delay_ms(&self) -> u64 {
        poll_interval_ms(self.polling_state(), self.terminal_focused)
    }

    pub fn command_refresh_delay_ms() -> u64 {
        COMMAND_REFRESH_DELAY_MS
    }

    pub fn apply_refresh(
        &mut self,
        playback: Option<PlaybackSnapshot>,
        mut devices: Vec<PlaybackDevice>,
        now_ms: u64,
    ) {
        if let Some(device) = playback.as_ref().map(|playback| playback.device.clone()) {
            if !devices.iter().any(|candidate| candidate.id == device.id) {
                devices.insert(0, device);
            }
        }
        let active = playback
            .as_ref()
            .map(|playback| playback.device.clone())
            .or_else(|| devices.iter().find(|device| device.is_active).cloned());
        let status = if playback.is_some() {
            PlaybackStatus::Ready
        } else if active.is_none() {
            PlaybackStatus::NoDevice
        } else {
            PlaybackStatus::NothingPlaying
        };
        let progress = playback.as_ref().and_then(|playback| {
            playback.item.as_ref().map(|item| {
                reconcile_progress_anchor(
                    self.state.progress.as_ref(),
                    &ProgressReport {
                        item_key: item.key(),
                        progress_ms: playback.progress_ms,
                        duration_ms: item.duration_ms,
                        is_playing: playback.is_playing,
                    },
                    now_ms,
                )
            })
        });
        let notice = if status == PlaybackStatus::NoDevice {
            Some(PlaybackNotice {
                kind: "no-device".to_owned(),
                message: "Open Spotify on a device, or choose an available device.".to_owned(),
            })
        } else if playback
            .as_ref()
            .is_some_and(|playback| playback.device.is_restricted)
        {
            let name = playback
                .as_ref()
                .map(|playback| playback.device.name.as_str())
                .unwrap_or("This device");
            Some(PlaybackNotice {
                kind: "restricted-device".to_owned(),
                message: format!("{name} does not accept Web API controls."),
            })
        } else {
            None
        };
        self.state = PlaybackViewState {
            status,
            playback,
            devices,
            progress,
            stale: false,
            notice,
        };
    }

    pub fn apply_failure(&mut self, failure: &ApiFailure) {
        let (kind, message) = playback_notice(failure);
        if self.state.playback.is_none() {
            self.state.status = PlaybackStatus::Error;
        }
        self.state.stale = self.state.playback.is_some();
        self.state.notice = Some(PlaybackNotice {
            kind: kind.to_owned(),
            message,
        });
    }

    pub fn set_notice(&mut self, kind: &str, message: impl Into<String>) {
        self.state.notice = Some(PlaybackNotice {
            kind: kind.to_owned(),
            message: message.into(),
        });
    }

    pub fn toggle(&mut self, now_ms: u64) -> Option<PlaybackCommand> {
        let device = self.controllable_device(false)?.id.clone();
        let playback = self.state.playback.as_mut()?;
        playback.is_playing = !playback.is_playing;
        let playing = playback.is_playing;
        self.sync_progress(now_ms);
        self.state.notice = None;
        Some(if playing {
            PlaybackCommand::Play(device)
        } else {
            PlaybackCommand::Pause(device)
        })
    }

    pub fn skip_next(&mut self) -> Option<PlaybackCommand> {
        let device = self.controllable_device(false)?.id.clone();
        Some(PlaybackCommand::Next(device))
    }

    pub fn previous(&mut self) -> Option<PlaybackCommand> {
        let device = self.controllable_device(false)?.id.clone();
        Some(PlaybackCommand::Previous(device))
    }

    pub fn seek_by(&mut self, delta_ms: i64, now_ms: u64) -> Option<PlaybackCommand> {
        let progress = self.state.progress.as_ref()?;
        let position = get_interpolated_progress_ms(progress, now_ms) as i64 + delta_ms;
        self.seek_to(position, now_ms)
    }

    pub fn seek_to(&mut self, position_ms: i64, now_ms: u64) -> Option<PlaybackCommand> {
        let device = self.controllable_device(false)?.id.clone();
        let playback = self.state.playback.as_mut()?;
        let duration = playback.item.as_ref()?.duration_ms;
        let next = position_ms.clamp(0, i64::from(duration)) as u32;
        playback.progress_ms = next;
        self.sync_progress(now_ms);
        self.state.notice = None;
        Some(PlaybackCommand::Seek {
            position_ms: next,
            device_id: device,
        })
    }

    pub fn adjust_volume(&mut self, delta: i32) -> Option<PlaybackCommand> {
        let device = self.controllable_device(true)?;
        let current = device.volume_percent?;
        let device_id = device.id.clone();
        self.set_volume(i32::from(current) + delta, device_id)
    }

    pub fn toggle_mute(&mut self) -> Option<PlaybackCommand> {
        let device = self.controllable_device(true)?;
        let current = device.volume_percent?;
        let device_id = device.id.clone();
        let (volume, remembered) = resolve_mute_toggle(current, self.remembered_volume);
        self.remembered_volume = remembered;
        self.set_volume(i32::from(volume), device_id)
    }

    pub fn toggle_shuffle(&mut self) -> Option<PlaybackCommand> {
        let device = self.controllable_device(false)?.id.clone();
        let playback = self.state.playback.as_mut()?;
        playback.shuffle_state = !playback.shuffle_state;
        let enabled = playback.shuffle_state;
        self.state.notice = None;
        Some(PlaybackCommand::Shuffle {
            enabled,
            device_id: device,
        })
    }

    pub fn cycle_repeat(&mut self) -> Option<PlaybackCommand> {
        let device = self.controllable_device(false)?.id.clone();
        let playback = self.state.playback.as_mut()?;
        playback.repeat_state = cycle_repeat_state(playback.repeat_state);
        let state = playback.repeat_state;
        self.state.notice = None;
        Some(PlaybackCommand::Repeat {
            state,
            device_id: device,
        })
    }

    pub fn transfer_to(&mut self, device_id: &str, play: bool) -> Option<PlaybackCommand> {
        let device = self
            .state
            .devices
            .iter()
            .find(|device| device.id.as_deref() == Some(device_id))
            .cloned();
        let Some(device) = device else {
            self.set_notice("no-device", "That Spotify device is no longer available.");
            return None;
        };
        if device.id.is_none() {
            self.set_notice("no-device", "That Spotify device is no longer available.");
            return None;
        }
        if device.is_restricted {
            self.set_notice(
                "restricted-device",
                format!("{} does not accept Web API controls.", device.name),
            );
            return None;
        }
        for candidate in &mut self.state.devices {
            candidate.is_active = candidate.id.as_deref() == Some(device_id);
        }
        self.state.notice = None;
        Some(PlaybackCommand::Transfer {
            device_id: device_id.to_owned(),
            play,
        })
    }

    fn set_volume(&mut self, requested: i32, device_id: Option<String>) -> Option<PlaybackCommand> {
        let volume = requested.clamp(0, 100) as u8;
        for device in &mut self.state.devices {
            if device.id == device_id {
                device.volume_percent = Some(volume);
            }
        }
        if let Some(playback) = self.state.playback.as_mut() {
            if playback.device.id == device_id {
                playback.device.volume_percent = Some(volume);
            }
        }
        self.state.notice = None;
        Some(PlaybackCommand::Volume {
            percent: volume,
            device_id,
        })
    }

    fn sync_progress(&mut self, now_ms: u64) {
        let Some(playback) = self.state.playback.clone() else {
            self.state.progress = None;
            return;
        };
        self.state.progress = playback.item.as_ref().map(|item| {
            reconcile_progress_anchor(
                self.state.progress.as_ref(),
                &ProgressReport {
                    item_key: item.key(),
                    progress_ms: playback.progress_ms,
                    duration_ms: item.duration_ms,
                    is_playing: playback.is_playing,
                },
                now_ms,
            )
        });
    }

    fn controllable_device(&mut self, require_volume: bool) -> Option<PlaybackDevice> {
        let device = self
            .state
            .playback
            .as_ref()
            .map(|playback| playback.device.clone())
            .or_else(|| {
                self.state
                    .devices
                    .iter()
                    .find(|device| device.is_active)
                    .cloned()
            });
        let Some(device) = device else {
            self.set_notice(
                "no-device",
                "No active Spotify device. Press d to choose one.",
            );
            return None;
        };
        if device.is_restricted {
            self.set_notice(
                "restricted-device",
                format!("{} does not accept Web API controls.", device.name),
            );
            return None;
        }
        if require_volume && !device.supports_volume {
            self.set_notice(
                "unsupported-volume",
                format!("{} does not expose volume control.", device.name),
            );
            return None;
        }
        Some(device)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeat_mute_and_poll_policy() {
        assert_eq!(cycle_repeat_state(RepeatState::Off), RepeatState::Context);
        assert_eq!(cycle_repeat_state(RepeatState::Context), RepeatState::Track);
        assert_eq!(cycle_repeat_state(RepeatState::Track), RepeatState::Off);
        assert_eq!(resolve_mute_toggle(40, 10), (0, 40));
        assert_eq!(resolve_mute_toggle(0, 40), (40, 40));
        assert_eq!(resolve_mute_toggle(0, 0), (1, 1));
        assert_eq!(poll_interval_ms(PollingPlaybackState::Playing, true), 3_000);
        assert_eq!(
            poll_interval_ms(PollingPlaybackState::Playing, false),
            8_000
        );
        assert_eq!(poll_interval_ms(PollingPlaybackState::Paused, true), 9_000);
        assert_eq!(
            poll_interval_ms(PollingPlaybackState::Inactive, true),
            15_000
        );
    }

    #[test]
    fn progress_clock_matches_the_existing_behavior() {
        let anchor = ProgressAnchor {
            duration_ms: 10_000,
            is_playing: true,
            item_key: "track:one".to_owned(),
            received_at_ms: 1_000,
            reported_progress_ms: 8_000,
            correction_from_ms: 0,
            correction_started_at_ms: 1_000,
        };
        assert_eq!(get_interpolated_progress_ms(&anchor, 1_500), 8_500);
        assert_eq!(get_interpolated_progress_ms(&anchor, 5_000), 10_000);

        let paused = ProgressAnchor {
            is_playing: false,
            reported_progress_ms: 4_000,
            ..anchor.clone()
        };
        assert_eq!(get_interpolated_progress_ms(&paused, 9_000), 4_000);

        let previous = ProgressAnchor {
            duration_ms: 20_000,
            is_playing: true,
            item_key: "track:one".to_owned(),
            received_at_ms: 1_000,
            reported_progress_ms: 5_000,
            correction_from_ms: 0,
            correction_started_at_ms: 1_000,
        };
        let corrected = reconcile_progress_anchor(
            Some(&previous),
            &ProgressReport {
                duration_ms: 20_000,
                is_playing: true,
                item_key: "track:one".to_owned(),
                progress_ms: 5_500,
            },
            2_000,
        );
        assert_eq!(get_interpolated_progress_ms(&corrected, 2_000), 6_000);
        assert_eq!(get_interpolated_progress_ms(&corrected, 2_500), 6_000);
    }

    #[test]
    fn refresh_sets_no_device_and_keeps_stale_data_on_failure() {
        let mut controller = PlaybackController::default();
        controller.apply_refresh(None, Vec::new(), 0);
        assert_eq!(controller.state.status, PlaybackStatus::NoDevice);
        controller.apply_failure(&ApiFailure::Status {
            status: 403,
            message: "Premium required".to_owned(),
        });
        assert_eq!(controller.state.notice.unwrap().kind, "premium-required");
    }

    #[test]
    fn duration_and_progress_bar() {
        assert_eq!(format_duration(65_000), "1:05");
        assert_eq!(progress_bar(5_000, 10_000, 4, "=", "-"), "==--");
    }
}
