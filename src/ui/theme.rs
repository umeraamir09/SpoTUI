use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    Auto,
    Ansi256,
    Monochrome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeUiOptions {
    pub album_art: bool,
    pub animations: bool,
    pub ascii_artwork: bool,
    pub color_mode: ColorMode,
    pub theme_file: Option<std::path::PathBuf>,
    pub theme_preset: String,
    pub theme_preset_explicit: bool,
}

impl Default for RuntimeUiOptions {
    fn default() -> Self {
        Self {
            album_art: true,
            animations: true,
            ascii_artwork: false,
            color_mode: ColorMode::Auto,
            theme_file: None,
            theme_preset: "warm-phosphor".to_owned(),
            theme_preset_explicit: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

const fn hex(value: u32) -> Rgb {
    Rgb {
        red: ((value >> 16) & 0xff) as u8,
        green: ((value >> 8) & 0xff) as u8,
        blue: (value & 0xff) as u8,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeColors {
    pub background: Rgb,
    pub surface: Rgb,
    pub surface_raised: Rgb,
    pub text_primary: Rgb,
    pub text_secondary: Rgb,
    pub text_muted: Rgb,
    pub accent: Rgb,
    pub accent_secondary: Rgb,
    pub border: Rgb,
    pub error: Rgb,
    pub spotify: Rgb,
}

#[allow(clippy::too_many_arguments)]
const fn colors(
    background: u32,
    surface: u32,
    surface_raised: u32,
    text_primary: u32,
    text_secondary: u32,
    text_muted: u32,
    accent: u32,
    accent_secondary: u32,
    border: u32,
    error: u32,
    spotify: u32,
) -> ThemeColors {
    ThemeColors {
        background: hex(background),
        surface: hex(surface),
        surface_raised: hex(surface_raised),
        text_primary: hex(text_primary),
        text_secondary: hex(text_secondary),
        text_muted: hex(text_muted),
        accent: hex(accent),
        accent_secondary: hex(accent_secondary),
        border: hex(border),
        error: hex(error),
        spotify: hex(spotify),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemePreset {
    WarmPhosphor,
    MidnightBlue,
    ForestTerminal,
    Rosewave,
    TokyoNight,
    Dracula,
    CatppuccinMocha,
    Nord,
    SolarizedDark,
    Synthwave,
    GruvboxDark,
    AyuMirage,
    PaperLight,
    SolarizedLight,
    CatppuccinLatte,
    RosePineDawn,
}

pub const PRESETS: &[(&str, ThemePreset, ThemeColors)] = &[
    (
        "warm-phosphor",
        ThemePreset::WarmPhosphor,
        colors(
            0x0B0A08, 0x15110D, 0x201A14, 0xE8DCC8, 0xA99B89, 0x8F8577, 0xD4A24C, 0x789174,
            0x5C4B38, 0xD87973, 0x1ED760,
        ),
    ),
    (
        "midnight-blue",
        ThemePreset::MidnightBlue,
        colors(
            0x070B14, 0x0D1424, 0x151F35, 0xE6EEF9, 0xA8B7D0, 0x71819C, 0x5CC8FF, 0x8EA7FF,
            0x2B3B59, 0xFF7B8A, 0x1ED760,
        ),
    ),
    (
        "forest-terminal",
        ThemePreset::ForestTerminal,
        colors(
            0x07100B, 0x0B1A10, 0x12281A, 0xE4F2E7, 0xA5C3AD, 0x6F8E78, 0x7EDB96, 0xD4B86A,
            0x294532, 0xE07878, 0x1ED760,
        ),
    ),
    (
        "rosewave",
        ThemePreset::Rosewave,
        colors(
            0x100812, 0x1C0E20, 0x2A1530, 0xF7EAF5, 0xCBA8C8, 0x92758F, 0xF08AB8, 0x9F8CFF,
            0x53324F, 0xFF7C86, 0x1ED760,
        ),
    ),
    (
        "tokyo-night",
        ThemePreset::TokyoNight,
        colors(
            0x1A1B26, 0x24283B, 0x2F354A, 0xC0CAF5, 0xA9B1D6, 0x565F89, 0x7DCFFF, 0xBB9AF7,
            0x3B4261, 0xF7768E, 0x1BD760,
        ),
    ),
    (
        "dracula",
        ThemePreset::Dracula,
        colors(
            0x1E1F2C, 0x282A36, 0x343746, 0xF8F8F2, 0xD0D0C8, 0x6272A4, 0xBD93F9, 0x50FA7B,
            0x44475A, 0xFF5555, 0x1BD760,
        ),
    ),
    (
        "catppuccin-mocha",
        ThemePreset::CatppuccinMocha,
        colors(
            0x11111B, 0x181825, 0x1E1E2E, 0xCDD6F4, 0xBAC2DE, 0x6C7086, 0xCBA6F7, 0xA6E3A1,
            0x45475A, 0xF38BA8, 0x1BD760,
        ),
    ),
    (
        "nord",
        ThemePreset::Nord,
        colors(
            0x2E3440, 0x3B4252, 0x434C5E, 0xECEFF4, 0xD8DEE9, 0x7B88A1, 0x88C0D0, 0xB48EAD,
            0x4C566A, 0xBF616A, 0x1BD760,
        ),
    ),
    (
        "solarized-dark",
        ThemePreset::SolarizedDark,
        colors(
            0x002B36, 0x073642, 0x0A4A58, 0x93A1A1, 0x839496, 0x586E75, 0xD33682, 0x2AA198,
            0x4A6B7A, 0xDC322F, 0x1BD760,
        ),
    ),
    (
        "synthwave",
        ThemePreset::Synthwave,
        colors(
            0x0B0410, 0x160A22, 0x241236, 0xF0E6FF, 0xC9B0E3, 0x7A5A9E, 0xFF2D95, 0x00E5FF,
            0x452B63, 0xFF2D55, 0x1BD760,
        ),
    ),
    (
        "gruvbox-dark",
        ThemePreset::GruvboxDark,
        colors(
            0x282828, 0x32302F, 0x3C3836, 0xEBDBB2, 0xD5C4A1, 0x928374, 0xD79921, 0x98971A,
            0x504945, 0xCC241D, 0x1BD760,
        ),
    ),
    (
        "ayu-mirage",
        ThemePreset::AyuMirage,
        colors(
            0x1F2430, 0x252A37, 0x2D3341, 0xD9D7CE, 0xB8B5B0, 0x686B78, 0xFFD580, 0x80D4FF,
            0x424A5E, 0xF28779, 0x1BD760,
        ),
    ),
    (
        "paper-light",
        ThemePreset::PaperLight,
        colors(
            0xF5F0E8, 0xEDE6D6, 0xFCF8F0, 0x2C241B, 0x6B5E4F, 0x9E9485, 0xB85E2A, 0x5C8A7A,
            0xD0C5B4, 0xC6443E, 0x1BD760,
        ),
    ),
    (
        "solarized-light",
        ThemePreset::SolarizedLight,
        colors(
            0xFDF6E3, 0xEEE8D5, 0xFDF6E3, 0x073642, 0x586E75, 0x839496, 0xD33682, 0x2AA198,
            0x93A1A1, 0xDC322F, 0x1BD760,
        ),
    ),
    (
        "catppuccin-latte",
        ThemePreset::CatppuccinLatte,
        colors(
            0xEFF1F5, 0xE6E9EF, 0xDCE0E8, 0x4C4F69, 0x5C5F77, 0x9CA0B0, 0xDD7878, 0x40A02B,
            0xBCC0CC, 0xD20F39, 0x1BD760,
        ),
    ),
    (
        "rose-pine-dawn",
        ThemePreset::RosePineDawn,
        colors(
            0xFAF4ED, 0xF3EADE, 0xEBE0D0, 0x575279, 0x797593, 0x9893A5, 0xD7827E, 0x286983,
            0xD6CCC2, 0xB4637A, 0x1BD760,
        ),
    ),
];

const ANSI256: ThemeColors = colors(
    0x000000, 0x121212, 0x262626, 0xE4E4E4, 0xA8A8A8, 0x808080, 0xD7AF5F, 0x87AF87, 0x6C6C6C,
    0xD75F5F, 0x00D75F,
);
const MONOCHROME: ThemeColors = colors(
    0x000000, 0x000000, 0x121212, 0xFFFFFF, 0xD0D0D0, 0xA0A0A0, 0xFFFFFF, 0xE0E0E0, 0xB0B0B0,
    0xFFFFFF, 0xFFFFFF,
);

pub fn is_theme_preset_name(name: &str) -> bool {
    preset_by_name(name).is_some()
}

pub fn preset_by_name(name: &str) -> Option<ThemePreset> {
    PRESETS
        .iter()
        .find(|(preset_name, _, _)| *preset_name == name)
        .map(|(_, preset, _)| *preset)
}

pub fn preset_name(preset: ThemePreset) -> &'static str {
    PRESETS
        .iter()
        .find(|(_, candidate, _)| *candidate == preset)
        .map(|(name, _, _)| *name)
        .unwrap_or("warm-phosphor")
}

pub fn preset_colors(preset: ThemePreset) -> ThemeColors {
    PRESETS
        .iter()
        .find(|(_, candidate, _)| *candidate == preset)
        .map(|(_, _, colors)| *colors)
        .unwrap_or(PRESETS[0].2)
}

pub fn preset_map() -> std::collections::HashMap<&'static str, ThemePreset> {
    PRESETS
        .iter()
        .map(|(name, preset, _)| (*name, *preset))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glyphs {
    pub separator: &'static str,
    pub status_idle: &'static str,
    pub status_ready: &'static str,
    pub progress_complete: &'static str,
    pub progress_remaining: &'static str,
    pub shuffle: &'static str,
    pub previous: &'static str,
    pub play: &'static str,
    pub pause: &'static str,
    pub next: &'static str,
    pub repeat: &'static str,
}

const ASCII_GLYPHS: Glyphs = Glyphs {
    separator: "|",
    status_idle: "o",
    status_ready: "*",
    progress_complete: "=",
    progress_remaining: "-",
    shuffle: "S",
    previous: "|<",
    play: ">",
    pause: "||",
    next: ">|",
    repeat: "R",
};

fn unicode_glyphs() -> Glyphs {
    Glyphs {
        separator: "·",
        status_idle: "○",
        status_ready: "◆",
        progress_complete: "━",
        progress_remaining: "─",
        shuffle: "⇄",
        previous: "|<",
        play: ">",
        pause: "||",
        next: ">|",
        repeat: "↻",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppTheme {
    pub name: String,
    pub colors: ThemeColors,
    pub glyphs: Glyphs,
    pub borders: bool,
    pub unicode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomTheme {
    pub name: Option<String>,
    pub extends: Option<ThemePreset>,
    pub colors: ThemeColorOverrides,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ThemeColorOverrides {
    pub background: Option<Rgb>,
    pub surface: Option<Rgb>,
    pub surface_raised: Option<Rgb>,
    pub text_primary: Option<Rgb>,
    pub text_secondary: Option<Rgb>,
    pub text_muted: Option<Rgb>,
    pub accent: Option<Rgb>,
    pub accent_secondary: Option<Rgb>,
    pub border: Option<Rgb>,
    pub error: Option<Rgb>,
    pub spotify: Option<Rgb>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CustomThemeFile {
    name: Option<String>,
    #[serde(rename = "extends")]
    extends: Option<String>,
    colors: CustomColorFile,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CustomColorFile {
    background: Option<String>,
    #[serde(rename = "surfaceRaised")]
    surface_raised: Option<String>,
    surface: Option<String>,
    #[serde(rename = "textPrimary")]
    text_primary: Option<String>,
    #[serde(rename = "textSecondary")]
    text_secondary: Option<String>,
    #[serde(rename = "textMuted")]
    text_muted: Option<String>,
    accent: Option<String>,
    #[serde(rename = "accentSecondary")]
    accent_secondary: Option<String>,
    border: Option<String>,
    error: Option<String>,
    spotify: Option<String>,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ThemeValidationError(pub String);

pub fn parse_custom_theme(source: &str) -> Result<CustomTheme, ThemeValidationError> {
    let parsed: CustomThemeFile = serde_json::from_str(source)
        .map_err(|_| ThemeValidationError("Custom theme is not valid JSON.".to_owned()))?;
    if let Some(name) = &parsed.name {
        if !is_theme_name(name) {
            return Err(ThemeValidationError("Custom theme is invalid.".to_owned()));
        }
    }
    let extends = match parsed.extends {
        Some(name) => Some(
            preset_by_name(&name)
                .ok_or_else(|| ThemeValidationError("Custom theme is invalid.".to_owned()))?,
        ),
        None => None,
    };
    let colors = ThemeColorOverrides {
        background: parse_override(parsed.colors.background)?,
        surface: parse_override(parsed.colors.surface)?,
        surface_raised: parse_override(parsed.colors.surface_raised)?,
        text_primary: parse_override(parsed.colors.text_primary)?,
        text_secondary: parse_override(parsed.colors.text_secondary)?,
        text_muted: parse_override(parsed.colors.text_muted)?,
        accent: parse_override(parsed.colors.accent)?,
        accent_secondary: parse_override(parsed.colors.accent_secondary)?,
        border: parse_override(parsed.colors.border)?,
        error: parse_override(parsed.colors.error)?,
        spotify: parse_override(parsed.colors.spotify)?,
    };
    if colors == ThemeColorOverrides::default() {
        return Err(ThemeValidationError(
            "A custom theme must define at least one color".to_owned(),
        ));
    }
    Ok(CustomTheme {
        name: parsed.name,
        extends,
        colors,
    })
}

fn is_theme_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphanumeric())
        && chars.all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
}

fn parse_override(value: Option<String>) -> Result<Option<Rgb>, ThemeValidationError> {
    let Some(value) = value else {
        return Ok(None);
    };
    parse_hex(&value)
        .map(Some)
        .ok_or_else(|| ThemeValidationError("Custom theme is invalid.".to_owned()))
}

fn parse_hex(value: &str) -> Option<Rgb> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 && hex.len() != 8 {
        return None;
    }
    if !hex.chars().all(|character| character.is_ascii_hexdigit()) {
        return None;
    }
    Some(Rgb {
        red: u8::from_str_radix(&hex[0..2], 16).ok()?,
        green: u8::from_str_radix(&hex[2..4], 16).ok()?,
        blue: u8::from_str_radix(&hex[4..6], 16).ok()?,
    })
}

pub fn load_custom_theme_file(path: &std::path::Path) -> Result<CustomTheme, ThemeValidationError> {
    let source = std::fs::read_to_string(path).map_err(|_| {
        ThemeValidationError(format!(
            "Custom theme file was not found: {}",
            path.display()
        ))
    })?;
    parse_custom_theme(&source)
}

fn apply_overrides(mut colors: ThemeColors, overrides: &ThemeColorOverrides) -> ThemeColors {
    if let Some(value) = overrides.background {
        colors.background = value;
    }
    if let Some(value) = overrides.surface {
        colors.surface = value;
    }
    if let Some(value) = overrides.surface_raised {
        colors.surface_raised = value;
    }
    if let Some(value) = overrides.text_primary {
        colors.text_primary = value;
    }
    if let Some(value) = overrides.text_secondary {
        colors.text_secondary = value;
    }
    if let Some(value) = overrides.text_muted {
        colors.text_muted = value;
    }
    if let Some(value) = overrides.accent {
        colors.accent = value;
    }
    if let Some(value) = overrides.accent_secondary {
        colors.accent_secondary = value;
    }
    if let Some(value) = overrides.border {
        colors.border = value;
    }
    if let Some(value) = overrides.error {
        colors.error = value;
    }
    if let Some(value) = overrides.spotify {
        colors.spotify = value;
    }
    colors
}

pub fn terminal_supports_rgb() -> bool {
    let colorterm = std::env::var("COLORTERM").unwrap_or_default();
    colorterm.eq_ignore_ascii_case("truecolor") || colorterm.eq_ignore_ascii_case("24bit")
}

pub fn terminal_supports_256() -> bool {
    std::env::var("TERM").unwrap_or_default().contains("256")
}

pub fn resolve_app_theme(options: &RuntimeUiOptions, custom: Option<&CustomTheme>) -> AppTheme {
    let unicode = !options.ascii_artwork;
    let glyphs = if unicode {
        unicode_glyphs()
    } else {
        ASCII_GLYPHS
    };
    let resolved_mode = match options.color_mode {
        ColorMode::Monochrome => ColorMode::Monochrome,
        ColorMode::Ansi256 => ColorMode::Ansi256,
        ColorMode::Auto => {
            if terminal_supports_rgb() {
                ColorMode::Auto
            } else if terminal_supports_256() {
                ColorMode::Ansi256
            } else {
                ColorMode::Monochrome
            }
        }
    };
    if resolved_mode == ColorMode::Monochrome || resolved_mode == ColorMode::Ansi256 {
        let mode_name = if resolved_mode == ColorMode::Monochrome {
            "monochrome"
        } else {
            "ansi256"
        };
        return AppTheme {
            colors: if resolved_mode == ColorMode::Monochrome {
                MONOCHROME
            } else {
                ANSI256
            },
            glyphs,
            name: format!("{mode_name}-{}", if unicode { "unicode" } else { "ascii" }),
            borders: unicode,
            unicode,
        };
    }
    let preset = custom
        .and_then(|custom| custom.extends)
        .or_else(|| preset_by_name(&options.theme_preset))
        .unwrap_or(ThemePreset::WarmPhosphor);
    let mut palette = preset_colors(preset);
    if let Some(custom) = custom {
        palette = apply_overrides(palette, &custom.colors);
    }
    let name = custom
        .and_then(|custom| custom.name.clone())
        .unwrap_or_else(|| preset_name(preset).to_owned());
    AppTheme {
        colors: palette,
        glyphs,
        name: format!("{name}-{}", if unicode { "unicode" } else { "ascii" }),
        borders: unicode,
        unicode,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_theme_extends_a_preset_and_overrides_one_color() {
        let custom = parse_custom_theme(
            r##"{"name":"ocean-radio","extends":"midnight-blue","colors":{"accent":"#55DDEE"}}"##,
        )
        .unwrap();
        let options = RuntimeUiOptions {
            theme_preset: "warm-phosphor".to_owned(),
            color_mode: ColorMode::Auto,
            ..RuntimeUiOptions::default()
        };
        std::env::set_var("COLORTERM", "truecolor");
        let theme = resolve_app_theme(&options, Some(&custom));
        assert_eq!(theme.colors.accent, hex(0x55DDEE));
        assert_eq!(theme.colors.background, hex(0x070B14));
        assert!(theme.name.starts_with("ocean-radio"));
    }
}
