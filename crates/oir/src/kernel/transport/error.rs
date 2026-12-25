use std::fmt;

/// One streaming POST request.
#[derive(Debug, Clone)]
pub struct StreamRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportError {
    pub status: Option<u16>,
    pub message: String,
    pub retryable: bool,
    pub retry_after_ms: Option<u64>,
}

impl TransportError {
    pub(super) fn cancelled() -> Self {
        Self {
            status: None,
            message: "cancelled".to_owned(),
            retryable: false,
            retry_after_ms: None,
        }
    }

    pub(super) fn new(status: Option<u16>, message: String, retryable: bool) -> Self {
        Self {
            status,
            message,
            retryable,
            retry_after_ms: None,
        }
    }
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.status {
            Some(status) => write!(f, "http {status}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for TransportError {}

pub(super) fn retryable_status(status: u16) -> bool {
    status == 408 || status == 429 || (500..=599).contains(&status)
}

/// Parse Retry-After-Ms (preferred) or Retry-After (seconds) headers.
pub fn parse_retry_after_ms(headers: &[(String, String)]) -> Option<u64> {
    let first = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    };
    if let Some(ms) = first("retry-after-ms").and_then(|v| v.trim().parse::<u64>().ok()) {
        return Some(ms);
    }
    first("retry-after")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|secs| secs.saturating_mul(1000))
}
