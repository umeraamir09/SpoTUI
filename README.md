# SpoTUI

![Screenshot](./screenshot.png)

Quick install (latest):

```powershell
irm https://raw.githubusercontent.com/umeraamir09/SpoTUI/main/install.ps1 | iex
```

SpoTUI is a keyboard-first terminal remote for Spotify Connect. It controls playback on existing Spotify clients and does not stream audio.

## Features

- Spotify playback control from the terminal
- Device transfer and queue management
- Search tracks and add to queue
- Browse liked songs and playlists
- Optional synced lyrics panel
- Theme presets and custom theme files
- Keyboard and mouse support

## Requirements

- Rust and Cargo (to build from source), or a release binary
- Spotify account (Premium required for Spotify Connect playback control)
- Spotify app registered in the Spotify Developer Dashboard

## Spotify Configuration

1. Create an app in Spotify Developer Dashboard.
2. Add this Redirect URI exactly:

```text
http://127.0.0.1/callback
```

3. Start SpoTUI and provide your Client ID, or set:

```bash
export SPOTIFY_CLIENT_ID="your_client_id"
```

The app stores non-secret config in the platform config directory and keeps refresh tokens in the OS credential store.

## Installation

### From source

```bash
cargo run --release
```

The binary is `target/release/spotui`.

### Script installers

- macOS/Linux:

```bash
curl -fsSL https://raw.githubusercontent.com/umeraamir09/SpoTUI/main/install.sh | bash
```

- Windows PowerShell:

```powershell
irm https://raw.githubusercontent.com/umeraamir09/SpoTUI/main/install.ps1 | iex
```

## Usage

Run:

```bash
spotui
```

Common runtime flags:

```bash
spotui --no-animations
spotui --no-art
spotui --ascii
spotui --256-color
spotui --monochrome
spotui --theme warm-phosphor
spotui --theme midnight-blue
spotui --theme forest-terminal
spotui --theme rosewave
spotui --theme-file ./my-theme.json
```

## Configuration

- `SPOTIFY_CLIENT_ID`: provides Client ID without entering it in the UI
- `SPOTUI_INSTALL`: overrides installer destination path
- `--theme <name>`: select a built-in theme preset
- `--theme-file <path>`: load a custom JSON theme file

On Linux, config lives in `~/.config/spotui/config.toml`. On macOS it lives in `~/Library/Application Support/UmrooFM`. On Windows it lives in `%APPDATA%\UmrooFM`.

Custom theme JSON example:

```json
{
  "name": "ocean-radio",
  "extends": "midnight-blue",
  "colors": {
    "accent": "#55DDEE",
    "textPrimary": "#F4FBFF",
    "surfaceRaised": "#102030"
  }
}
```

## Key Controls

- `Space`: play/pause
- `n` / `p`: next/previous
- `h` / `l` or Left/Right: seek 5s
- Shift+`h` / Shift+`l`: seek 30s
- `+` / `-`: volume
- `m`: mute
- `s`: shuffle
- `r`: repeat mode
- `d`: device picker
- `/`: search
- `u`: queue
- `b`: library
- `g`: browse
- `,`: themes
- `?`: key reference
- `q`: quit (when no input field is focused and the player is showing)
- `Ctrl+C`: quit from anywhere

## Lyrics

When the lyrics panel is open, SpoTUI checks local `.lrc` files in its config `lyrics` directory first, then falls back to LRCLIB. Lyrics failures do not impact playback.

## Development

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

## Project Structure

- `src/app` - terminal lifecycle and background tasks
- `src/auth` - OAuth PKCE flow and token lifecycle
- `src/config` - platform config paths and TOML config
- `src/spotify` - Spotify Web API client
- `src/playback` - playback state and command handling
- `src/discovery` - search, queue, liked songs, playlists
- `src/artwork` - vinyl rasterizer and artwork cache
- `src/input` - command routing
- `src/lyrics` - local and LRCLIB lyrics providers
- `src/ui` - ratatui layout, themes, and screens

## License

MIT (see `LICENSE`).
