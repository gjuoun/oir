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
#[cfg(feature = "tls")]
pub fn parse_retry_after_ms(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    if let Some(v) = headers.get("retry-after-ms")
        && let Ok(s) = v.to_str()
        && let Ok(ms) = s.trim().parse::<u64>()
    {
        return Some(ms);
    }
    if let Some(v) = headers.get(reqwest::header::RETRY_AFTER)
        && let Ok(s) = v.to_str()
        && let Ok(secs) = s.trim().parse::<u64>()
    {
        return Some(secs.saturating_mul(1000));
    }
    None
}
