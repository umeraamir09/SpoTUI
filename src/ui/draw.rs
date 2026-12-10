use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;

use crate::artwork::{decode_artwork_color, CHAR_LOWER, CHAR_UPPER};
use crate::discovery::{LibrarySection, LoadStatus};
use crate::lyrics::{active_lyrics_line, LyricsResult, LyricsStatus};
use crate::playback::{format_duration, progress_bar, PlaybackStatus};
use crate::ui::layout::LayoutMode;
use crate::ui::model::{ContextTab, FocusTarget, Hit, Model, Page, NAV_PAGES};
use crate::ui::spectrum::build_mirrored_spectrum;
use crate::ui::theme::{AppTheme, Rgb};

pub fn draw(frame: &mut Frame, model: &mut Model) {
    let area = frame.area();
    model.hits.clear();
    model.progress_rect = None;
    model.desired_vinyl = None;
    let background = color(model.theme.colors.background);
    fill(frame.buffer_mut(), area, background);
    let mode = model.layout(area.width, area.height);
    if mode == LayoutMode::TooSmall {
        let message = format!(
            "SpoTUI needs at least 52 columns by 16 rows.\nThis terminal is {}x{}.",
            area.width, area.height
        );
        paragraph(
            frame,
            area,
            &message,
            style_fg(&model.theme, model.theme.colors.text_primary),
            None,
        );
        return;
    }
    if !model.authed {
        draw_auth(frame, model, area);
        return;
    }
    let header_height = if mode == LayoutMode::Compact || model.page == Page::Player {
        1
    } else {
        2
    };
    let status_height = 1;
    let body = Rect {
        x: area.x,
        y: area.y + header_height,
        width: area.width,
        height: area.height.saturating_sub(header_height + status_height),
    };
    draw_header(
        frame,
        model,
        Rect {
            height: header_height,
            ..area
        },
        mode,
    );
    draw_status(
        frame,
        model,
        Rect {
            x: area.x,
            y: area.y + area.height.saturating_sub(status_height),
            width: area.width,
            height: status_height,
        },
        mode,
    );
    match model.page {
        Page::Player => draw_player(frame, model, body, mode),
        Page::Browse => draw_browse(frame, model, body),
        Page::Search => draw_search(frame, model, body),
        Page::Library => draw_library(frame, model, body),
        Page::Queue => draw_queue(frame, model, body),
        Page::Devices => draw_devices(frame, model, body),
        Page::Settings => draw_settings(frame, model, body),
        Page::Help => draw_help(frame, model, body),
    }
}

fn draw_auth(frame: &mut Frame, model: &mut Model, area: Rect) {
    let theme = model.theme.clone();
    let title = "SPOTUI";
    let mut lines = vec![
        Line::from(Span::styled(
            title,
            style_fg(&theme, theme.colors.accent).add_modifier(Modifier::BOLD),
        )),
        Line::from("Sign in to control Spotify Connect."),
        Line::from(""),
        Line::from("Register this redirect URI with your Spotify app:"),
        Line::from(Span::styled(
            "http://127.0.0.1/callback",
            style_fg(&theme, theme.colors.accent_secondary),
        )),
        Line::from(""),
        Line::from("Client ID"),
    ];
    let input = if model.auth_input.is_empty() {
        "type your client id".to_owned()
    } else {
        model.auth_input.clone()
    };
    lines.push(Line::from(Span::styled(
        input,
        style_fg(&theme, theme.colors.text_primary),
    )));
    lines.push(Line::from(""));
    let prompt = if model.auth_waiting {
        "Waiting for the browser. Esc cancels."
    } else {
        "Enter submits and opens Spotify."
    };
    lines.push(Line::from(prompt));
    if let Some(error) = &model.auth_error {
        lines.push(Line::from(Span::styled(
            error.clone(),
            style_fg(&theme, theme.colors.error),
        )));
    }
    let width = area.width.min(72);
    let height = (lines.len() as u16 + 2).min(area.height);
    let panel = Rect {
        x: area.x + area.width.saturating_sub(width) / 2,
        y: area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    };
    let block = bordered(&theme, "SPOTIFY");
    let inner = inner_rect(panel);
    frame.render_widget(block, panel);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
    push_hit(model, inner, Hit::AuthSubmit);
}

fn draw_header(frame: &mut Frame, model: &mut Model, area: Rect, mode: LayoutMode) {
    let theme = model.theme.clone();
    let word = if model.playing_wordmark() {
        "SPOTUI *"
    } else {
        "SPOTUI"
    };
    put(
        frame,
        area.x,
        area.y,
        word,
        style_fg(&theme, theme.colors.accent).add_modifier(Modifier::BOLD),
    );
    let mut x = area.x + area.width.saturating_sub(12);
    put(
        frame,
        x,
        area.y,
        "SET",
        style_fg(&theme, theme.colors.text_secondary),
    );
    push_hit(
        model,
        Rect {
            x,
            y: area.y,
            width: 3,
            height: 1,
        },
        Hit::Settings,
    );
    x = x.saturating_add(4);
    put(
        frame,
        x,
        area.y,
        "KEYS",
        style_fg(&theme, theme.colors.text_secondary),
    );
    push_hit(
        model,
        Rect {
            x,
            y: area.y,
            width: 4,
            height: 1,
        },
        Hit::Help,
    );
    if mode != LayoutMode::Compact && model.page != Page::Player && area.height > 1 {
        let mut cursor = area.x;
        for page in NAV_PAGES {
            let label = format!(
                "{}{}",
                if page == model.page { "> " } else { "  " },
                page.label()
            );
            let width = label.chars().count() as u16;
            put(
                frame,
                cursor,
                area.y + 1,
                &label,
                style_fg(
                    &theme,
                    if page == model.page {
                        theme.colors.accent
                    } else {
                        theme.colors.text_muted
                    },
                ),
            );
            push_hit(
                model,
                Rect {
                    x: cursor,
                    y: area.y + 1,
                    width,
                    height: 1,
                },
                Hit::Nav(page),
            );
            cursor = cursor.saturating_add(width + 1);
        }
    }
}

fn draw_status(frame: &mut Frame, model: &Model, area: Rect, mode: LayoutMode) {
    let theme = &model.theme;
    let device = model
        .playback
        .state
        .playback
        .as_ref()
        .map(|playback| playback.device.name.as_str())
        .or_else(|| {
            model
                .playback
                .state
                .devices
                .iter()
                .find(|device| device.is_active)
                .map(|device| device.name.as_str())
        })
        .unwrap_or("none");
    let status = if model.playback.state.stale {
        "STALE"
    } else if model
        .playback
        .state
        .playback
        .as_ref()
        .is_some_and(|playback| playback.is_playing)
    {
        "PLAYING"
    } else if model.playback.state.status == PlaybackStatus::NoDevice {
        "NO DEVICE"
    } else {
        "PAUSED"
    };
    let hints = match mode {
        LayoutMode::Compact => "/ FIND  U QUEUE  B LIB".to_owned(),
        LayoutMode::Medium => "/ search  u queue  b library  d device".to_owned(),
        _ => format!("device: {device}  / search  u queue  b library  d devices  q quit"),
    };
    let right = format!(
        "{} FOCUS {} / {status}",
        theme.glyphs.status_ready,
        model.focus.label()
    );
    put(
        frame,
        area.x,
        area.y,
        &hints,
        style_fg(theme, theme.colors.text_secondary),
    );
    let right_x = area.x + area.width.saturating_sub(right.chars().count() as u16);
    put(
        frame,
        right_x,
        area.y,
        &right,
        style_fg(theme, theme.colors.accent_secondary),
    );
}

fn draw_player(frame: &mut Frame, model: &mut Model, area: Rect, mode: LayoutMode) {
    if let Some(notice) = model.notice.clone() {
        put(
            frame,
            area.x,
            area.y,
            &clip(&notice, area.width as usize),
            style_fg(&model.theme, model.theme.colors.error),
        );
    }
    let content = Rect {
        x: area.x,
        y: area.y + u16::from(model.notice.is_some()),
        width: area.width,
        height: area
            .height
            .saturating_sub(u16::from(model.notice.is_some())),
    };
    if mode == LayoutMode::Compact {
        let vinyl_height = content.height.min(8);
        draw_vinyl(
            frame,
            model,
            Rect {
                height: vinyl_height,
                ..content
            },
        );
        let rest = Rect {
            x: content.x,
            y: content.y + vinyl_height,
            width: content.width,
            height: content.height.saturating_sub(vinyl_height),
        };
        draw_foundation(frame, model, rest, mode);
        return;
    }
    let left_width = (content.width as u32 * 42 / 100).max(20) as u16;
    let left = Rect {
        width: left_width.min(content.width),
        ..content
    };
    let right = Rect {
        x: content.x + left.width,
        y: content.y,
        width: content.width.saturating_sub(left.width),
        height: content.height,
    };
    draw_vinyl(frame, model, left);
    let panel_height = (right.height / 2).max(4);
    draw_context(
        frame,
        model,
        Rect {
            height: panel_height,
            ..right
        },
    );
    draw_foundation(
        frame,
        model,
        Rect {
            x: right.x,
            y: right.y + panel_height,
            width: right.width,
            height: right.height.saturating_sub(panel_height),
        },
        mode,
    );
}

fn draw_vinyl(frame: &mut Frame, model: &mut Model, area: Rect) {
    let padding = 1;
    let inner = Rect {
        x: area.x + padding.min(area.width / 2),
        y: area.y,
        width: area.width.saturating_sub(padding * 2),
        height: area.height,
    };
    model.desired_vinyl = Some((inner.width, inner.height));
    if let Some(artwork) = model.artwork_frame.clone() {
        let origin_x = inner.x + inner.width.saturating_sub(artwork.width) / 2;
        let origin_y = inner.y + inner.height.saturating_sub(artwork.height) / 2;
        let buffer = frame.buffer_mut();
        for row in 0..artwork.height.min(inner.height) {
            for column in 0..artwork.width.min(inner.width) {
                let index = usize::from(row) * usize::from(artwork.width) + usize::from(column);
                let symbol = match artwork.characters.get(index).copied().unwrap_or(0) {
                    CHAR_UPPER => "▀",
                    CHAR_LOWER => "▄",
                    _ => " ",
                };
                let mut style = Style::default();
                if let Some((red, green, blue)) = artwork
                    .foreground
                    .get(index)
                    .copied()
                    .and_then(decode_artwork_color)
                {
                    style = style.fg(Color::Rgb(red, green, blue));
                }
                if let Some((red, green, blue)) = artwork
                    .background
                    .get(index)
                    .copied()
                    .and_then(decode_artwork_color)
                {
                    style = style.bg(Color::Rgb(red, green, blue));
                }
                let x = origin_x + column;
                let y = origin_y + row;
                if x < inner.x + inner.width && y < inner.y + inner.height {
                    buffer[(x, y)].set_symbol(symbol).set_style(style);
                }
            }
        }
        return;
    }
    draw_ascii_record(frame, model, inner);
}

fn draw_ascii_record(frame: &mut Frame, model: &Model, area: Rect) {
    let theme = &model.theme;
    let radius = (area.width.min(area.height.saturating_mul(2)) / 2).max(1);
    let center_x = area.x + area.width / 2;
    let center_y = area.y + area.height / 2;
    let marker = model.frame_index % 8;
    for row in 0..area.height {
        for column in 0..area.width {
            let dx = i32::from(column) - i32::from(area.width / 2);
            let dy = (i32::from(row) - i32::from(area.height / 2)) * 2;
            let distance = ((dx * dx + dy * dy) as f64).sqrt();
            if distance > f64::from(radius) {
                continue;
            }
            let symbol = if distance < 1.5 {
                "·"
            } else if (column as usize + row as usize) % 8 == marker && model.playing_wordmark() {
                "+"
            } else {
                "o"
            };
            put(
                frame,
                area.x + column,
                area.y + row,
                symbol,
                style_fg(theme, theme.colors.accent),
            );
        }
    }
    let _ = center_x;
    let _ = center_y;
}

fn draw_context(frame: &mut Frame, model: &mut Model, area: Rect) {
    let theme = model.theme.clone();
    let tabs = [
        (ContextTab::Queue, "QUEUE"),
        (ContextTab::Lyrics, "LYRICS"),
        (ContextTab::Info, "INFO"),
        (ContextTab::Device, "DEVICE"),
    ];
    let mut x = area.x;
    for (tab, label) in tabs {
        let styled = if tab == model.context {
            theme.colors.accent
        } else {
            theme.colors.text_muted
        };
        put(frame, x, area.y, label, style_fg(&theme, styled));
        push_hit(
            model,
            Rect {
                x,
                y: area.y,
                width: label.len() as u16,
                height: 1,
            },
            Hit::Context(tab),
        );
        x = x.saturating_add(label.len() as u16 + 1);
    }
    let body = Rect {
        x: area.x,
        y: area.y + 1,
        width: area.width,
        height: area.height.saturating_sub(1),
    };
    match model.context {
        ContextTab::Queue => draw_queue_lines(frame, model, body, true),
        ContextTab::Lyrics => draw_lyrics(frame, model, body),
        ContextTab::Info => {
            let item = model
                .playback
                .state
                .playback
                .as_ref()
                .and_then(|playback| playback.item.as_ref());
            let text = match item {
                Some(item) => format!(
                    "{}\n{}\n{}\n{}",
                    item.title,
                    item.artist_line(),
                    item.album.clone().unwrap_or_default(),
                    if item.is_local {
                        "Local file"
                    } else {
                        "Spotify"
                    }
                ),
                None => "Nothing is playing.".to_owned(),
            };
            paragraph(
                frame,
                body,
                &text,
                style_fg(&theme, theme.colors.text_primary),
                None,
            );
        }
        ContextTab::Device => {
            let device = model
                .playback
                .state
                .playback
                .as_ref()
                .map(|playback| playback.device.name.clone());
            let count = model.playback.state.devices.len();
            paragraph(
                frame,
                body,
                &format!(
                    "Active: {}\n{} available. Press d to transfer.",
                    device.unwrap_or_else(|| "none".to_owned()),
                    count
                ),
                style_fg(&theme, theme.colors.text_primary),
                None,
            );
        }
    }
}

fn draw_foundation(frame: &mut Frame, model: &mut Model, area: Rect, mode: LayoutMode) {
    let theme = model.theme.clone();
    let playback = model.playback.state.playback.clone();
    let Some(playback) = playback else {
        let message = match model.playback.state.status {
            PlaybackStatus::NoDevice => "No active Spotify device. Press d to choose one.",
            PlaybackStatus::NothingPlaying => "Device ready. Start playback in Spotify.",
            PlaybackStatus::Error => model
                .playback
                .state
                .notice
                .as_ref()
                .map(|notice| notice.message.as_str())
                .unwrap_or("Playback data is unavailable."),
            _ => "Waiting for Spotify...",
        };
        paragraph(
            frame,
            area,
            message,
            style_fg(&theme, theme.colors.text_secondary),
            None,
        );
        return;
    };
    let Some(item) = playback.item.clone() else {
        paragraph(
            frame,
            area,
            "Nothing is playing.",
            style_fg(&theme, theme.colors.text_secondary),
            None,
        );
        return;
    };
    let mut y = area.y;
    if mode == LayoutMode::Large || model.notice.is_none() {
        let rows = build_mirrored_spectrum(
            &item.key(),
            model.spectrum_phase,
            area.width as usize,
            if mode == LayoutMode::Large { 4 } else { 2 },
            theme.unicode,
        );
        for row in rows.iter().take(area.height as usize / 2) {
            put(
                frame,
                area.x,
                y,
                row,
                style_fg(
                    &theme,
                    if playback.is_playing {
                        theme.colors.accent
                    } else {
                        theme.colors.text_muted
                    },
                ),
            );
            y += 1;
        }
    }
    put(
        frame,
        area.x,
        y,
        &clip(&item.title, area.width as usize),
        style_fg(&theme, theme.colors.text_primary).add_modifier(Modifier::BOLD),
    );
    y += 1;
    let subtitle = format!(
        "{}  {}",
        item.artist_line(),
        item.album.clone().unwrap_or_default()
    );
    put(
        frame,
        area.x,
        y,
        &clip(&subtitle, area.width as usize),
        style_fg(&theme, theme.colors.text_secondary),
    );
    y += 1;
    let play = if playback.is_playing {
        theme.glyphs.pause
    } else {
        theme.glyphs.play
    };
    let transport = format!(
        " {} {} {} {} {} {} ",
        theme.glyphs.shuffle,
        theme.glyphs.previous,
        play,
        theme.glyphs.next,
        theme.glyphs.repeat,
        playback.repeat_state.as_str()
    );
    put(
        frame,
        area.x,
        y,
        &transport,
        style_fg(
            &theme,
            if model.focus == FocusTarget::Transport {
                theme.colors.accent
            } else {
                theme.colors.text_primary
            },
        ),
    );
    let labels = [
        (Hit::Shuffle, 1usize),
        (Hit::Previous, 3),
        (Hit::Toggle, 5),
        (Hit::NextTrack, 7),
        (Hit::Repeat, 9),
    ];
    for (hit, word) in labels {
        let start = transport
            .split_whitespace()
            .take(word.saturating_sub(1))
            .map(|part| part.chars().count() + 1)
            .sum::<usize>();
        push_hit(
            model,
            Rect {
                x: area.x + start as u16,
                y,
                width: 2,
                height: 1,
            },
            hit,
        );
    }
    y += 1;
    let progress = model.progress_ms();
    let bar_width = area.width.saturating_sub(14).max(4) as usize;
    let bar = progress_bar(
        progress,
        item.duration_ms,
        bar_width,
        theme.glyphs.progress_complete,
        theme.glyphs.progress_remaining,
    );
    let line = format!(
        "{} {} {}",
        format_duration(progress),
        bar,
        format_duration(item.duration_ms)
    );
    put(
        frame,
        area.x,
        y,
        &clip(&line, area.width as usize),
        style_fg(
            &theme,
            if model.focus == FocusTarget::Progress {
                theme.colors.accent
            } else {
                theme.colors.text_primary
            },
        ),
    );
    model.progress_rect = Some(Rect {
        x: area.x + 6,
        y,
        width: bar_width as u16,
        height: 1,
    });
    push_hit(
        model,
        model.progress_rect.unwrap_or_default(),
        Hit::Progress,
    );
    y += 1;
    let volume = playback
        .device
        .volume_percent
        .map(|volume| format!("{volume}%"))
        .unwrap_or_else(|| "n/a".to_owned());
    let volume_line = format!("vol - {volume} +  m");
    put(
        frame,
        area.x,
        y,
        &volume_line,
        style_fg(
            &theme,
            if model.focus == FocusTarget::Volume {
                theme.colors.accent
            } else {
                theme.colors.text_secondary
            },
        ),
    );
    push_hit(
        model,
        Rect {
            x: area.x + 4,
            y,
            width: 1,
            height: 1,
        },
        Hit::VolumeDown,
    );
    push_hit(
        model,
        Rect {
            x: area.x + volume_line.len() as u16 - 3,
            y,
            width: 1,
            height: 1,
        },
        Hit::VolumeUp,
    );
    push_hit(
        model,
        Rect {
            x: area.x + volume_line.len() as u16 - 1,
            y,
            width: 1,
            height: 1,
        },
        Hit::Mute,
    );
    let _ = area;
}

fn draw_browse(frame: &mut Frame, model: &Model, area: Rect) {
    paragraph(
        frame,
        area,
        "BROWSE\n\nThis Spotify connection exposes track search, your library, queue, and devices.\nFeatured and recommendation feeds are not available through this application yet.\n\nPress Enter or / to search.",
        style_fg(&model.theme, model.theme.colors.text_primary),
        Some(&model.theme),
    );
}

fn draw_search(frame: &mut Frame, model: &mut Model, area: Rect) {
    let theme = model.theme.clone();
    let query = if model.search.query.is_empty() {
        "search tracks".to_owned()
    } else {
        model.search.query.clone()
    };
    put(
        frame,
        area.x,
        area.y,
        &format!("/ {query}"),
        style_fg(
            &theme,
            if model.search_input_focused {
                theme.colors.accent
            } else {
                theme.colors.text_primary
            },
        ),
    );
    let state = match model.search.status {
        LoadStatus::Loading => "searching...",
        LoadStatus::Empty => "no tracks",
        LoadStatus::Error => "search failed",
        LoadStatus::Idle => "type to search",
        LoadStatus::Ready => "enter plays, a queues, f saves, v playlist, o opens",
    };
    put(
        frame,
        area.x,
        area.y + 1,
        state,
        style_fg(&theme, theme.colors.text_muted),
    );
    if let Some(error) = model.search.error.clone() {
        put(
            frame,
            area.x,
            area.y + 2,
            &clip(&error, area.width as usize),
            style_fg(&theme, theme.colors.error),
        );
    }
    draw_media_rows(
        frame,
        model,
        Rect {
            y: area.y + 3,
            height: area.height.saturating_sub(3),
            ..area
        },
        &model.search.page.items.clone(),
        model.search.selected,
    );
}

fn draw_queue(frame: &mut Frame, model: &mut Model, area: Rect) {
    draw_queue_lines(frame, model, area, false);
}

fn draw_queue_lines(frame: &mut Frame, model: &mut Model, area: Rect, embedded: bool) {
    let theme = model.theme.clone();
    let current = model.queue.snapshot.currently_playing.clone();
    let mut y = area.y;
    if let Some(current) = current {
        put(
            frame,
            area.x,
            y,
            &clip(&format!("now  {}", current.title), area.width as usize),
            style_fg(&theme, theme.colors.accent),
        );
        y += 1;
    }
    let items = model.queue.snapshot.items.clone();
    let selected = model.queue.selected;
    let list_area = Rect {
        y,
        height: area.height.saturating_sub(y - area.y),
        ..area
    };
    if items.is_empty() && !embedded {
        paragraph(
            frame,
            list_area,
            queue_message(model),
            style_fg(&theme, theme.colors.text_secondary),
            None,
        );
        return;
    }
    draw_media_rows(frame, model, list_area, &items, selected);
}

fn queue_message(model: &Model) -> &'static str {
    match model.queue.status {
        LoadStatus::Loading => "Loading the queue...",
        LoadStatus::Error => "The queue could not be loaded.",
        _ => "The queue is empty.",
    }
}

fn draw_library(frame: &mut Frame, model: &mut Model, area: Rect) {
    let theme = model.theme.clone();
    let liked = if model.library.section == LibrarySection::Liked
        && model.library.active_playlist.is_none()
    {
        theme.colors.accent
    } else {
        theme.colors.text_muted
    };
    let lists = if model.library.section == LibrarySection::Playlists
        && model.library.active_playlist.is_none()
    {
        theme.colors.accent
    } else {
        theme.colors.text_muted
    };
    put(frame, area.x, area.y, "LIKED", style_fg(&theme, liked));
    put(
        frame,
        area.x + 8,
        area.y,
        "PLAYLISTS",
        style_fg(&theme, lists),
    );
    if let Some(playlist) = model.library.active_playlist.clone() {
        put(
            frame,
            area.x,
            area.y + 1,
            &clip(
                &format!("{}  backspace returns", playlist.name),
                area.width as usize,
            ),
            style_fg(&theme, theme.colors.text_secondary),
        );
        let items = model.library.playlist_items.items.clone();
        draw_media_rows(
            frame,
            model,
            Rect {
                y: area.y + 2,
                height: area.height.saturating_sub(2),
                ..area
            },
            &items,
            model.library.selected,
        );
        return;
    }
    let list_area = Rect {
        y: area.y + 1,
        height: area.height.saturating_sub(1),
        ..area
    };
    if model.library.section == LibrarySection::Liked {
        let items = model.library.liked.items.clone();
        draw_media_rows(frame, model, list_area, &items, model.library.selected);
    } else {
        let playlists = model.library.playlists.items.clone();
        let start = window_start(
            model.library.selected,
            playlists.len(),
            list_area.height as usize,
        );
        for (offset, playlist) in playlists
            .iter()
            .enumerate()
            .skip(start)
            .take(list_area.height as usize)
        {
            let y = list_area.y + (offset - start) as u16;
            let style = if offset == model.library.selected {
                style_fg(&theme, theme.colors.background).bg(color(theme.colors.accent))
            } else {
                style_fg(&theme, theme.colors.text_primary)
            };
            put(
                frame,
                list_area.x,
                y,
                &clip(
                    &format!("{}  {}", playlist.name, playlist.owner),
                    list_area.width as usize,
                ),
                style,
            );
            push_hit(
                model,
                Rect {
                    x: list_area.x,
                    y,
                    width: list_area.width,
                    height: 1,
                },
                Hit::Row(offset),
            );
        }
    }
}

fn draw_devices(frame: &mut Frame, model: &mut Model, area: Rect) {
    let theme = model.theme.clone();
    put(
        frame,
        area.x,
        area.y,
        "Enter transfers. Shift+Enter transfers and plays.",
        style_fg(&theme, theme.colors.text_muted),
    );
    let devices = model.playback.state.devices.clone();
    let start = window_start(
        model.device_selected,
        devices.len(),
        area.height.saturating_sub(1) as usize,
    );
    for (offset, device) in devices
        .iter()
        .enumerate()
        .skip(start)
        .take(area.height.saturating_sub(1) as usize)
    {
        let y = area.y + 1 + (offset - start) as u16;
        let mark = if device.is_active { "*" } else { " " };
        let restricted = if device.is_restricted {
            " restricted"
        } else {
            ""
        };
        let style = if offset == model.device_selected {
            style_fg(&theme, theme.colors.background).bg(color(theme.colors.accent))
        } else {
            style_fg(&theme, theme.colors.text_primary)
        };
        put(
            frame,
            area.x,
            y,
            &clip(
                &format!(
                    "{mark} {} ({}){restricted}",
                    device.name, device.device_type
                ),
                area.width as usize,
            ),
            style,
        );
        push_hit(
            model,
            Rect {
                x: area.x,
                y,
                width: area.width,
                height: 1,
            },
            Hit::Row(offset),
        );
    }
}

fn draw_settings(frame: &mut Frame, model: &mut Model, area: Rect) {
    let theme = model.theme.clone();
    put(
        frame,
        area.x,
        area.y,
        "Choose a theme. Enter saves it.",
        style_fg(&theme, theme.colors.text_secondary),
    );
    let start = window_start(
        model.settings_index,
        crate::ui::theme::PRESETS.len(),
        area.height.saturating_sub(1) as usize,
    );
    for (offset, (name, _, _)) in crate::ui::theme::PRESETS
        .iter()
        .enumerate()
        .skip(start)
        .take(area.height.saturating_sub(1) as usize)
    {
        let y = area.y + 1 + (offset - start) as u16;
        let style = if offset == model.settings_index {
            style_fg(&theme, theme.colors.background).bg(color(theme.colors.accent))
        } else {
            style_fg(&theme, theme.colors.text_primary)
        };
        put(frame, area.x, y, name, style);
    }
}

fn draw_help(frame: &mut Frame, model: &Model, area: Rect) {
    paragraph(
        frame,
        area,
        "Q quit   Esc back   Tab focus\nSpace play/pause   N/P next/previous\nH/Left L/Right seek 5s   Shift+H/L seek 30s\n+ - volume   M mute   S shuffle   R repeat\nD devices   / search   U queue   B library   G browse\nY lyrics   I info   J/K scroll lyrics\nSearch: Enter play  A queue  F save  V playlist  O open\nDevices: Enter transfer  Shift+Enter play\nLibrary: H/L section  Enter open/play  Backspace back",
        style_fg(&model.theme, model.theme.colors.text_primary),
        Some(&model.theme),
    );
}

fn draw_lyrics(frame: &mut Frame, model: &mut Model, area: Rect) {
    let theme = model.theme.clone();
    match (&model.lyrics_status, model.lyrics.clone()) {
        (LyricsStatus::Loading, _) => put(
            frame,
            area.x,
            area.y,
            "Loading lyrics...",
            style_fg(&theme, theme.colors.text_muted),
        ),
        (_, Some(LyricsResult::Synced { lines, source })) => {
            let active = active_lyrics_line(&lines, model.progress_ms()).unwrap_or(0);
            let offset = model.lyrics_offset.unwrap_or(0);
            let center = area.height as i32 / 2;
            let start = (active as i32 - center + offset).max(0) as usize;
            for row in 0..area.height as usize {
                let index = start + row;
                let Some(line) = lines.get(index) else { break };
                let style = if Some(index) == active_lyrics_line(&lines, model.progress_ms()) {
                    style_fg(&theme, theme.colors.accent).add_modifier(Modifier::BOLD)
                } else {
                    style_fg(&theme, theme.colors.text_secondary)
                };
                put(
                    frame,
                    area.x,
                    area.y + row as u16,
                    &clip(&line.text, area.width as usize),
                    style,
                );
            }
            let _ = source;
        }
        (_, Some(LyricsResult::Plain { text, .. })) => paragraph(
            frame,
            area,
            &text,
            style_fg(&theme, theme.colors.text_primary),
            None,
        ),
        (LyricsStatus::Unavailable, _) => put(
            frame,
            area.x,
            area.y,
            "Lyrics are unavailable for this track.",
            style_fg(&theme, theme.colors.text_muted),
        ),
        _ => put(
            frame,
            area.x,
            area.y,
            "Open lyrics with Y.",
            style_fg(&theme, theme.colors.text_muted),
        ),
    }
}

fn draw_media_rows(
    frame: &mut Frame,
    model: &mut Model,
    area: Rect,
    items: &[crate::discovery::MediaItem],
    selected: usize,
) {
    let theme = model.theme.clone();
    if items.is_empty() {
        return;
    }
    let start = window_start(selected, items.len(), area.height as usize);
    for (offset, item) in items
        .iter()
        .enumerate()
        .skip(start)
        .take(area.height as usize)
    {
        let y = area.y + (offset - start) as u16;
        let explicit = if item.explicit { "E " } else { "  " };
        let label = format!(
            "{explicit}{}  {}  {}",
            item.title,
            item.artist_line(),
            format_duration(item.duration_ms)
        );
        let style = if offset == selected {
            style_fg(&theme, theme.colors.background).bg(color(theme.colors.accent))
        } else {
            style_fg(&theme, theme.colors.text_primary)
        };
        put(frame, area.x, y, &clip(&label, area.width as usize), style);
        push_hit(
            model,
            Rect {
                x: area.x,
                y,
                width: area.width,
                height: 1,
            },
            Hit::Row(offset),
        );
    }
}

fn window_start(selected: usize, len: usize, height: usize) -> usize {
    if height == 0 || len <= height {
        0
    } else {
        selected.saturating_sub(height / 2).min(len - height)
    }
}

fn paragraph(frame: &mut Frame, area: Rect, text: &str, style: Style, theme: Option<&AppTheme>) {
    let paragraph = Paragraph::new(text.to_owned())
        .style(style)
        .wrap(Wrap { trim: false });
    if let Some(theme) = theme.filter(|theme| theme.borders) {
        let block = bordered(theme, "");
        frame.render_widget(block, area);
        frame.render_widget(paragraph, inner_rect(area));
    } else {
        frame.render_widget(paragraph, area);
    }
}

fn bordered<'a>(theme: &'a AppTheme, title: &'a str) -> Block<'a> {
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_style(style_fg(theme, theme.colors.border))
        .style(Style::default().bg(color(theme.colors.background)));
    if !title.is_empty() {
        block = block.title(title);
    }
    block
}

fn inner_rect(area: Rect) -> Rect {
    Rect {
        x: area.x + 1,
        y: area.y + 1,
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    }
}

fn put(frame: &mut Frame, x: u16, y: u16, text: &str, style: Style) {
    frame.buffer_mut().set_string(x, y, text, style);
}

fn fill(buffer: &mut ratatui::buffer::Buffer, area: Rect, background: Color) {
    for row in area.y..area.y.saturating_add(area.height) {
        for column in area.x..area.x.saturating_add(area.width) {
            buffer[(column, row)].set_symbol(" ").set_bg(background);
        }
    }
}

fn push_hit(model: &mut Model, rect: Rect, hit: Hit) {
    if rect.width > 0 && rect.height > 0 {
        model.hits.push((rect, hit));
    }
}

fn style_fg(theme: &AppTheme, rgb: Rgb) -> Style {
    Style::default()
        .fg(color(rgb))
        .bg(color(theme.colors.background))
}

fn color(rgb: Rgb) -> Color {
    Color::Rgb(rgb.red, rgb.green, rgb.blue)
}

fn clip(value: &str, width: usize) -> String {
    let mut output = String::new();
    for character in value.chars() {
        if output.chars().count() + 1 > width {
            break;
        }
        output.push(character);
    }
    output
}

impl Model {
    fn playing_wordmark(&self) -> bool {
        self.options.animations
            && self.terminal_focused
            && self
                .playback
                .state
                .playback
                .as_ref()
                .is_some_and(|playback| playback.is_playing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::RuntimeUiOptions;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    #[test]
    fn auth_screen_asks_for_a_client_id_and_too_small_explains_the_minimum() {
        let mut model = Model::new(RuntimeUiOptions::default(), None, None, None);
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &mut model)).unwrap();
        let text = buffer_text(terminal.backend());
        assert!(text.contains("Client ID"));
        assert!(text.contains("127.0.0.1/callback"));

        let mut tiny = Terminal::new(TestBackend::new(40, 10)).unwrap();
        tiny.draw(|frame| draw(frame, &mut model)).unwrap();
        let text = buffer_text(tiny.backend());
        assert!(text.contains("52"));
        assert!(text.contains("16"));
    }

    fn buffer_text(backend: &TestBackend) -> String {
        backend
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }
}
