//! SpoTUI is a terminal remote for Spotify Connect. It does not stream audio.

#![forbid(unsafe_code)]

pub mod api_error;
pub mod app;
pub mod artwork;
pub mod auth;
pub mod config;
pub mod discovery;
pub mod input;
pub mod lyrics;
pub mod platform;
pub mod playback;
pub mod spotify;
pub mod ui;
