use std::fmt;

/// Failures from the Spotify Web API and token endpoint that are safe to show.
/// Access tokens and Authorization headers are never stored here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiFailure {
    RateLimit { retry_after_ms: u64 },
    Status { status: u16, message: String },
    InvalidResponse,
    Network,
    ReauthorizationRequired,
}

impl fmt::Display for ApiFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RateLimit { retry_after_ms } => write!(
                formatter,
                "Spotify is rate limiting requests. Retry in {}s.",
                retry_after_ms.div_ceil(1_000)
            ),
            Self::Status { status, message } => {
                write!(formatter, "Spotify request failed ({status}): {message}")
            }
            Self::InvalidResponse => formatter.write_str("Spotify returned an invalid response"),
            Self::Network => formatter.write_str("Spotify could not be reached"),
            Self::ReauthorizationRequired => {
                formatter.write_str("Spotify authorization must be renewed")
            }
        }
    }
}

impl std::error::Error for ApiFailure {}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TokenError {
    #[error("Spotify authorization must be renewed")]
    ReauthorizationRequired,
    #[error("{0}")]
    Unavailable(String),
}

impl TokenError {
    pub fn into_api(self) -> ApiFailure {
        match self {
            Self::ReauthorizationRequired => ApiFailure::ReauthorizationRequired,
            Self::Unavailable(_) => ApiFailure::Network,
        }
    }
}

pub fn playback_notice(failure: &ApiFailure) -> (&'static str, String) {
    match failure {
        ApiFailure::RateLimit { retry_after_ms } => (
            "rate-limit",
            format!(
                "Spotify is rate limiting requests. Retry in {}s.",
                retry_after_ms.div_ceil(1_000)
            ),
        ),
        ApiFailure::Status {
            status: 403,
            message,
        } if message.to_lowercase().contains("premium") => (
            "premium-required",
            "Spotify Premium is required for playback controls.".to_owned(),
        ),
        ApiFailure::Status { status: 403, .. } => (
            "forbidden",
            "Spotify rejected this control. Check the device and account permissions.".to_owned(),
        ),
        ApiFailure::Status { status: 404, .. } => (
            "no-device",
            "Spotify could not find an active playback device.".to_owned(),
        ),
        ApiFailure::ReauthorizationRequired => (
            "network",
            "Spotify authorization must be renewed.".to_owned(),
        ),
        _ => (
            "network",
            "Spotify could not be reached. Last known playback is marked stale.".to_owned(),
        ),
    }
}

pub fn discovery_message(failure: &ApiFailure) -> String {
    match failure {
        ApiFailure::RateLimit { retry_after_ms } => format!(
            "Spotify is rate limiting requests. Retry in {}s.",
            retry_after_ms.div_ceil(1_000)
        ),
        ApiFailure::Status {
            status: 403,
            message,
        } if message.to_lowercase().contains("premium") => {
            "Spotify Premium is required for this action.".to_owned()
        }
        ApiFailure::Status { status: 403, .. } => {
            "Spotify denied this action. Reconnect if library or playlist permissions changed."
                .to_owned()
        }
        ApiFailure::Status { status: 404, .. } => {
            "No active Spotify device is available for this action.".to_owned()
        }
        ApiFailure::Status { message, .. } => format!("Spotify error: {message}"),
        ApiFailure::ReauthorizationRequired => "Spotify authorization must be renewed.".to_owned(),
        _ => "Spotify could not be reached. Check the connection and try again.".to_owned(),
    }
}
