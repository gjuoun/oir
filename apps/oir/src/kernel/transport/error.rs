/// One streaming POST request.
#[derive(Debug, Clone)]
pub struct StreamRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", transport_message(.status.as_ref(), message))]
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

fn transport_message(status: Option<&u16>, message: &str) -> String {
    match status {
        Some(status) => format!("http {status}: {message}"),
        None => message.to_owned(),
    }
}

pub(super) fn retryable_status(status: u16) -> bool {
    status == 408 || status == 429 || (500..=599).contains(&status)
}

/// Parse Retry-After-Ms (preferred) or Retry-After (seconds) headers.
#[cfg(feature = "tls")]
pub fn parse_retry_after_ms(headers: &[(String, String)]) -> Option<u64> {
    let get = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim())
    };
    if let Some(s) = get("retry-after-ms")
        && let Ok(ms) = s.parse::<u64>()
    {
        return Some(ms);
    }
    if let Some(s) = get("retry-after")
        && let Ok(secs) = s.parse::<u64>()
    {
        return Some(secs.saturating_mul(1000));
    }
    None
}
