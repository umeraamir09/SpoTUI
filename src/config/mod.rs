use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::ui::theme::{self, ColorMode, RuntimeUiOptions, ThemePreset};

impl RuntimeUiOptions {
    pub fn from_args(arguments: &[String]) -> Result<Self, String> {
        let mut options = Self::default();
        let mut index = 0;
        while index < arguments.len() {
            let argument = arguments[index].as_str();
            let (name, inline) = argument
                .split_once('=')
                .map(|(name, value)| (name, Some(value.to_owned())))
                .unwrap_or((argument, None));
            match name {
                "--no-animations" => options.animations = false,
                "--no-art" => options.album_art = false,
                "--ascii" => options.ascii_artwork = true,
                "--256-color" => options.color_mode = ColorMode::Ansi256,
                "--monochrome" => options.color_mode = ColorMode::Monochrome,
                "--theme" => {
                    let value = take_option(arguments, &mut index, inline)?;
                    options.theme_preset = value;
                    options.theme_preset_explicit = true;
                }
                "--theme-file" => {
                    let value = take_option(arguments, &mut index, inline)?;
                    options.theme_file = Some(PathBuf::from(value));
                }
                "--help" | "-h" => {
                    return Err("help".to_owned());
                }
                other if other.starts_with('-') => {
                    return Err(format!("Unknown option: {other}"));
                }
                other => return Err(format!("Unexpected argument: {other}")),
            }
            index += 1;
        }
        if options.ascii_artwork {
            options.album_art = false;
        }
        if arguments.iter().any(|argument| argument == "--monochrome") {
            options.color_mode = ColorMode::Monochrome;
        }
        Ok(options)
    }
}

fn take_option(
    arguments: &[String],
    index: &mut usize,
    inline: Option<String>,
) -> Result<String, String> {
    if let Some(value) = inline {
        if value.is_empty() {
            return Err("Option value is missing".to_owned());
        }
        return Ok(value);
    }
    let value = arguments.get(*index + 1).ok_or("Option value is missing")?;
    if value.starts_with('-') {
        return Err("Option value is missing".to_owned());
    }
    *index += 1;
    Ok(value.clone())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
}

pub fn current_platform() -> Platform {
    if cfg!(windows) {
        Platform::Windows
    } else if cfg!(target_os = "macos") {
        Platform::MacOs
    } else {
        Platform::Linux
    }
}

pub fn config_directory_from(
    platform: Platform,
    home: &Path,
    appdata: Option<&str>,
    xdg_config_home: Option<&str>,
) -> PathBuf {
    match platform {
        Platform::Windows => {
            let base = appdata
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData").join("Roaming"));
            base.join("UmrooFM")
        }
        Platform::MacOs => home
            .join("Library")
            .join("Application Support")
            .join("UmrooFM"),
        Platform::Linux => {
            let base = xdg_config_home
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".config"));
            base.join("spotui")
        }
    }
}

pub fn config_directory() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    config_directory_from(
        current_platform(),
        &home,
        std::env::var("APPDATA").ok().as_deref(),
        std::env::var("XDG_CONFIG_HOME").ok().as_deref(),
    )
}

pub fn config_path() -> PathBuf {
    config_directory().join("config.toml")
}

pub fn lyrics_directory() -> PathBuf {
    config_directory().join("lyrics")
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ConfigError(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigValues {
    pub client_id: Option<String>,
    pub theme_preset: Option<String>,
}

pub fn validate_spotify_client_id(client_id: &str) -> Result<String, ConfigError> {
    let trimmed = client_id.trim();
    if trimmed.len() < 10 {
        return Err(ConfigError("Spotify Client ID is too short".to_owned()));
    }
    if trimmed.len() > 128 {
        return Err(ConfigError("Spotify Client ID is too long".to_owned()));
    }
    if !trimmed
        .chars()
        .all(|character| character.is_ascii_alphanumeric())
    {
        return Err(ConfigError(
            "Spotify Client ID must contain only letters and numbers".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

fn validate_theme_preset(preset: &str) -> Result<String, ConfigError> {
    let trimmed = preset.trim();
    let mut chars = trimmed.chars();
    let Some(first) = chars.next() else {
        return Err(ConfigError("Theme preset name is invalid".to_owned()));
    };
    if trimmed.len() > 64
        || !first.is_ascii_lowercase() && !first.is_ascii_digit()
        || !chars.all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
    {
        return Err(ConfigError("Theme preset name is invalid".to_owned()));
    }
    Ok(trimmed.to_owned())
}

pub struct FileConfigStore {
    pub path: PathBuf,
}

impl FileConfigStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn default_location() -> Self {
        Self::new(config_path())
    }

    pub fn read(&self) -> Result<ConfigValues, ConfigError> {
        if !self.path.exists() {
            return Ok(ConfigValues {
                client_id: None,
                theme_preset: None,
            });
        }
        let source = fs::read_to_string(&self.path)
            .map_err(|_| ConfigError("The UmrooFM config file is invalid".to_owned()))?;
        parse_config(&source)
    }

    pub fn set_client_id(&self, client_id: &str) -> Result<(), ConfigError> {
        let client_id = validate_spotify_client_id(client_id)?;
        self.set_string("spotify", "client_id", &client_id)
    }

    pub fn set_theme_preset(&self, preset: &str) -> Result<(), ConfigError> {
        let preset = validate_theme_preset(preset)?;
        if !theme::is_theme_preset_name(&preset) {
            return Err(ConfigError("Theme preset name is invalid".to_owned()));
        }
        self.set_string("ui", "theme", &preset)
    }

    fn set_string(&self, section: &str, key: &str, value: &str) -> Result<(), ConfigError> {
        let source = if self.path.exists() {
            fs::read_to_string(&self.path)
                .map_err(|_| ConfigError("The UmrooFM config file is invalid".to_owned()))?
        } else {
            String::new()
        };
        if !source.is_empty() {
            parse_config(&source)?;
        }
        let content = update_toml_string(&source, section, key, &escape_toml(value));
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|_| {
                ConfigError("The UmrooFM config file could not be saved".to_owned())
            })?;
        }
        let temporary = self.path.with_extension("toml.tmp");
        let mut file = fs::File::create(&temporary)
            .map_err(|_| ConfigError("The UmrooFM config file could not be saved".to_owned()))?;
        file.write_all(content.as_bytes())
            .map_err(|_| ConfigError("The UmrooFM config file could not be saved".to_owned()))?;
        fs::rename(&temporary, &self.path)
            .map_err(|_| ConfigError("The UmrooFM config file could not be saved".to_owned()))?;
        Ok(())
    }
}

fn parse_config(source: &str) -> Result<ConfigValues, ConfigError> {
    let parsed: toml::Value = source
        .parse()
        .map_err(|_| ConfigError("The UmrooFM config file is invalid".to_owned()))?;
    let table = parsed
        .as_table()
        .ok_or_else(|| ConfigError("The UmrooFM config file is invalid".to_owned()))?;
    let client_id = table
        .get("spotify")
        .and_then(|section| section.get("client_id"))
        .map(|value| {
            value
                .as_str()
                .ok_or_else(|| ConfigError("The UmrooFM config file is invalid".to_owned()))
                .and_then(validate_spotify_client_id)
        })
        .transpose()?;
    let theme_preset = table
        .get("ui")
        .and_then(|section| section.get("theme"))
        .map(|value| {
            value
                .as_str()
                .ok_or_else(|| ConfigError("The UmrooFM config file is invalid".to_owned()))
                .map(str::to_owned)
        })
        .transpose()?;
    Ok(ConfigValues {
        client_id,
        theme_preset,
    })
}

fn escape_toml(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn update_toml_string(source: &str, section: &str, key: &str, escaped_value: &str) -> String {
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let trimmed = source.trim_end_matches(['\r', '\n']);
    let mut lines: Vec<String> = if trimmed.is_empty() {
        Vec::new()
    } else {
        trimmed
            .split('\n')
            .map(|line| line.trim_end_matches('\r').to_owned())
            .collect()
    };
    let section_header = format!("[{section}]");
    let setting = format!("{key} = \"{escaped_value}\"");
    let section_index = lines.iter().position(|line| line.trim() == section_header);
    let Some(section_index) = section_index else {
        if lines.is_empty() {
            return format!("{section_header}{newline}{setting}{newline}");
        }
        if lines.last().is_some_and(|line| !line.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push(section_header);
        lines.push(setting);
        lines.push(String::new());
        return format!("{}{newline}", lines.join(newline));
    };
    let next_section = lines
        .iter()
        .enumerate()
        .position(|(index, line)| index > section_index && is_section_header(line))
        .unwrap_or(lines.len());
    if let Some(setting_index) = lines.iter().enumerate().position(|(index, line)| {
        index > section_index && index < next_section && toml_key_matches(line, key)
    }) {
        lines[setting_index] = setting;
    } else {
        lines.insert(next_section, setting);
    }
    format!("{}{newline}", lines.join(newline))
}

fn toml_key_matches(line: &str, key: &str) -> bool {
    let Some((left, _)) = line.split_once('=') else {
        return false;
    };
    left.trim() == key
}

fn is_section_header(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with('[') && trimmed.contains(']')
}

pub fn preset_from_name(name: &str) -> Option<ThemePreset> {
    theme::preset_by_name(name)
}

pub fn environment_client_id() -> Option<String> {
    std::env::var("SPOTIFY_CLIENT_ID")
        .ok()
        .and_then(|value| validate_spotify_client_id(&value).ok())
}

pub fn read_known_config(store: &FileConfigStore) -> ConfigValues {
    store.read().unwrap_or(ConfigValues {
        client_id: None,
        theme_preset: None,
    })
}

#[allow(dead_code)]
pub fn theme_names() -> HashMap<&'static str, ThemePreset> {
    theme::preset_map()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_runtime_flags() {
        let options = RuntimeUiOptions::from_args(&[
            "--no-art".to_owned(),
            "--no-animations".to_owned(),
            "--theme".to_owned(),
            "midnight-blue".to_owned(),
            "--theme-file=./mine.json".to_owned(),
            "--256-color".to_owned(),
        ])
        .unwrap();
        assert!(!options.album_art);
        assert!(!options.animations);
        assert_eq!(options.theme_preset, "midnight-blue");
        assert!(options.theme_preset_explicit);
        assert_eq!(options.color_mode, ColorMode::Ansi256);
        assert_eq!(options.theme_file.unwrap(), PathBuf::from("./mine.json"));
    }

    #[test]
    fn ascii_disables_album_art_and_monochrome_wins() {
        let options = RuntimeUiOptions::from_args(&[
            "--ascii".to_owned(),
            "--256-color".to_owned(),
            "--monochrome".to_owned(),
        ])
        .unwrap();
        assert!(options.ascii_artwork);
        assert!(!options.album_art);
        assert_eq!(options.color_mode, ColorMode::Monochrome);
    }

    #[test]
    fn config_paths_follow_the_existing_layout() {
        let home = Path::new("/home/listener");
        assert_eq!(
            config_directory_from(Platform::Linux, home, None, None),
            PathBuf::from("/home/listener/.config/spotui")
        );
        assert_eq!(
            config_directory_from(Platform::Linux, home, None, Some("/xdg")),
            PathBuf::from("/xdg/spotui")
        );
        assert_eq!(
            config_directory_from(Platform::MacOs, home, None, None),
            PathBuf::from("/home/listener/Library/Application Support/UmrooFM")
        );
        assert_eq!(
            config_directory_from(Platform::Windows, home, Some("C:/App"), None),
            PathBuf::from("C:/App/UmrooFM")
        );
    }

    #[test]
    fn client_id_validation_and_toml_update_preserve_other_keys() {
        assert!(validate_spotify_client_id("short").is_err());
        assert_eq!(
            validate_spotify_client_id(" abcdefghij ").unwrap(),
            "abcdefghij"
        );
        let source = "[spotify]\nclient_id = \"oldvalue123\"\nextra = 1\n";
        let updated = update_toml_string(source, "ui", "theme", "warm-phosphor");
        assert!(updated.contains("client_id = \"oldvalue123\""));
        assert!(updated.contains("extra = 1"));
        assert!(updated.contains("[ui]"));
        assert!(updated.contains("theme = \"warm-phosphor\""));
        let directory = std::env::temp_dir().join(format!("spotui-config-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let store = FileConfigStore::new(directory.join("config.toml"));
        store.set_client_id("abcdefghij").unwrap();
        store.set_theme_preset("rosewave").unwrap();
        let values = store.read().unwrap();
        assert_eq!(values.client_id.as_deref(), Some("abcdefghij"));
        assert_eq!(values.theme_preset.as_deref(), Some("rosewave"));
        let _ = fs::remove_dir_all(&directory);
    }
}
