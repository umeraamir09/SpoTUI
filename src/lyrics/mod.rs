use std::path::Path;

use unicode_normalization::UnicodeNormalization;

use crate::playback::PlaybackItem;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsTrackIdentity {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_seconds: u32,
    pub spotify_track_id: Option<String>,
}

impl LyricsTrackIdentity {
    pub fn from_item(item: &PlaybackItem) -> Option<Self> {
        if item.kind != crate::playback::ItemKind::Track {
            return None;
        }
        Some(Self {
            title: item.title.clone(),
            artist: item.artists.first().cloned().unwrap_or_default(),
            album: item.album.clone(),
            duration_seconds: item.duration_ms / 1_000,
            spotify_track_id: item.id.clone(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncedLyricsLine {
    pub at_ms: u32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LyricsResult {
    Synced {
        lines: Vec<SyncedLyricsLine>,
        source: String,
    },
    Plain {
        text: String,
        source: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LyricsStatus {
    Idle,
    Loading,
    Ready,
    Unavailable,
}

pub fn normalize_lyrics_part(value: Option<&str>) -> String {
    let mut cleaned = String::new();
    for character in value.unwrap_or("").nfkd() {
        if ('\u{0300}'..='\u{036f}').contains(&character) {
            continue;
        }
        cleaned.push(character);
    }
    let mut dashed = String::new();
    let mut pending_dash = false;
    for character in cleaned.to_lowercase().chars() {
        if character.is_ascii_alphanumeric() {
            if pending_dash && !dashed.is_empty() {
                dashed.push('-');
            }
            pending_dash = false;
            dashed.push(character);
        } else {
            pending_dash = true;
        }
    }
    dashed
}

pub fn lyrics_cache_key(track: &LyricsTrackIdentity) -> String {
    [
        normalize_lyrics_part(Some(&track.artist)),
        normalize_lyrics_part(Some(&track.title)),
        normalize_lyrics_part(track.album.as_deref()),
        track.duration_seconds.to_string(),
    ]
    .join("_")
}

pub fn parse_lrc(source: &str) -> Vec<SyncedLyricsLine> {
    let source = source.trim_start_matches('\u{feff}');
    let mut lines = Vec::new();
    for raw_line in source.split('\n') {
        let raw_line = raw_line.trim_end_matches('\r');
        let text = strip_lrc_tags(raw_line).trim().to_owned();
        for timestamp in lrc_timestamps(raw_line) {
            lines.push(SyncedLyricsLine {
                at_ms: timestamp,
                text: text.clone(),
            });
        }
    }
    lines.sort_by_key(|line| line.at_ms);
    lines
}

fn strip_lrc_tags(line: &str) -> String {
    let mut rest = line;
    while rest.starts_with('[') {
        let Some(end) = rest.find(']') else {
            break;
        };
        rest = rest[end + 1..].trim_start();
    }
    rest.to_owned()
}

fn lrc_timestamps(line: &str) -> Vec<u32> {
    let bytes = line.as_bytes();
    let mut index = 0;
    let mut stamps = Vec::new();
    while index < bytes.len() {
        if bytes[index] != b'[' {
            index += 1;
            continue;
        }
        let start = index + 1;
        let Some(relative_end) = line[start..].find(']') else {
            break;
        };
        let body = &line[start..start + relative_end];
        if let Some(at_ms) = parse_timestamp(body) {
            stamps.push(at_ms);
        }
        index = start + relative_end + 1;
    }
    stamps
}

fn parse_timestamp(body: &str) -> Option<u32> {
    let (minutes, rest) = body.split_once(':')?;
    if minutes.is_empty()
        || minutes.len() > 3
        || !minutes.chars().all(|character| character.is_ascii_digit())
    {
        return None;
    }
    let (seconds, fraction) = match rest.split_once(['.', ':']) {
        Some((seconds, fraction)) => (seconds, fraction),
        None => (rest, "0"),
    };
    if seconds.len() != 2 || !seconds.chars().all(|character| character.is_ascii_digit()) {
        return None;
    }
    if fraction.is_empty()
        || fraction.len() > 3
        || !fraction.chars().all(|character| character.is_ascii_digit())
    {
        return None;
    }
    let minutes: u32 = minutes.parse().ok()?;
    let seconds: u32 = seconds.parse().ok()?;
    let fraction_ms = format!("0.{fraction}").parse::<f64>().ok()? * 1_000.0;
    Some((minutes * 60 + seconds) * 1_000 + fraction_ms.round() as u32)
}

pub fn active_lyrics_line(lines: &[SyncedLyricsLine], progress_ms: u32) -> Option<usize> {
    let mut active = None;
    for (index, line) in lines.iter().enumerate() {
        if line.at_ms > progress_ms {
            break;
        }
        active = Some(index);
    }
    active
}

pub fn local_lrc_candidates(track: &LyricsTrackIdentity) -> Vec<String> {
    let mut names = Vec::new();
    if let Some(id) = track.spotify_track_id.as_ref().filter(|id| !id.is_empty()) {
        names.push(format!("{id}.lrc"));
    }
    names.push(format!("{}.lrc", lyrics_cache_key(track)));
    names
}

pub fn read_local_lrc(directory: &Path, track: &LyricsTrackIdentity) -> Option<LyricsResult> {
    for name in local_lrc_candidates(track) {
        let path = directory.join(name);
        let Ok(source) = std::fs::read_to_string(path) else {
            continue;
        };
        let lines = parse_lrc(&source);
        if !lines.is_empty() {
            return Some(LyricsResult::Synced {
                lines,
                source: "Local LRC".to_owned(),
            });
        }
        let plain = source.trim();
        if !plain.is_empty() {
            return Some(LyricsResult::Plain {
                text: plain.to_owned(),
                source: "Local LRC".to_owned(),
            });
        }
    }
    None
}

pub fn lrclib_url(track: &LyricsTrackIdentity) -> String {
    let mut url = url::Url::parse("https://lrclib.net/api/get").expect("static url");
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("track_name", &track.title);
        query.append_pair("artist_name", &track.artist);
        query.append_pair("duration", &track.duration_seconds.to_string());
        if let Some(album) = track
            .album
            .as_ref()
            .filter(|album| !album.trim().is_empty())
        {
            query.append_pair("album_name", album);
        }
    }
    url.to_string()
}

pub fn lyrics_from_lrclib(payload: &serde_json::Value) -> Option<LyricsResult> {
    let synced = payload
        .get("syncedLyrics")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let lines = parse_lrc(synced);
    if !lines.is_empty() {
        return Some(LyricsResult::Synced {
            lines,
            source: "LRCLIB".to_owned(),
        });
    }
    let plain = payload
        .get("plainLyrics")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .trim();
    if plain.is_empty() {
        None
    } else {
        Some(LyricsResult::Plain {
            text: plain.to_owned(),
            source: "LRCLIB".to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_parses_lrc() {
        assert_eq!(normalize_lyrics_part(Some("Café Vol. 2")), "cafe-vol-2");
        let lines = parse_lrc("\u{feff}[00:12.50]Hello\n[01:02.03][01:03]Next\n");
        assert_eq!(lines[0].at_ms, 12_500);
        assert_eq!(lines[0].text, "Hello");
        assert_eq!(lines[1].at_ms, 62_030);
        assert_eq!(lines[2].at_ms, 63_000);
        assert_eq!(lines[1].text, "Next");
        assert_eq!(active_lyrics_line(&lines, 12_499), None);
        assert_eq!(active_lyrics_line(&lines, 12_500), Some(0));
        assert_eq!(active_lyrics_line(&lines, 62_100), Some(1));
    }

    #[test]
    fn local_file_beats_plain_metadata_tags() {
        let directory = std::env::temp_dir().join(format!("spotui-lyrics-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let track = LyricsTrackIdentity {
            title: "Warm Receiver".to_owned(),
            artist: "Signal Unit".to_owned(),
            album: Some("Night Signals".to_owned()),
            duration_seconds: 240,
            spotify_track_id: Some("track-one".to_owned()),
        };
        std::fs::write(directory.join("track-one.lrc"), "[00:01.00]Line\n").unwrap();
        match read_local_lrc(&directory, &track).unwrap() {
            LyricsResult::Synced { lines, source } => {
                assert_eq!(source, "Local LRC");
                assert_eq!(lines[0].text, "Line");
            }
            LyricsResult::Plain { .. } => panic!("expected synced lyrics"),
        }
        let _ = std::fs::remove_dir_all(&directory);
    }
}
