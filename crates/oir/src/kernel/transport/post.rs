use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::StreamRequest;
use super::error::{TransportError, parse_retry_after_ms, retryable_status};
use super::sse::{SseEvent, SseParser};

impl TransportError {
    pub fn cancelled() -> Self {
        Self {
            status: None,
            message: "cancelled".to_owned(),
            retryable: false,
            retry_after_ms: None,
        }
    }

    fn new(status: Option<u16>, message: String, retryable: bool) -> Self {
        Self {
            status,
            message,
            retryable,
            retry_after_ms: None,
        }
    }
}

/// POST req as an SSE stream. Feeds every response chunk into an
/// SseParser and calls on_event per event; stops promptly on cancel.
/// Connect timeout 30s; per-chunk idle timeout 120s.
pub async fn post_stream(
    req: StreamRequest,
    cancel: &CancellationToken,
    mut on_event: impl FnMut(&SseEvent),
) -> Result<(), TransportError> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| TransportError::new(None, format!("client build failed: {e}"), true))?;
    let mut builder = client.post(&req.url).body(req.body);
    for (name, value) in &req.headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    let send = builder.send();
    let mut resp = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(TransportError::cancelled()),
        result = tokio::time::timeout(Duration::from_secs(120), send) => {
            match result {
                Err(_) => {
                    return Err(TransportError::new(None, "request timed out".to_owned(), true));
                }
                Ok(Err(e)) => {
                    if cancel.is_cancelled() {
                        return Err(TransportError::cancelled());
                    }
                    return Err(TransportError::new(None, format!("request failed: {e}"), true));
                }
                Ok(Ok(resp)) => resp,
            }
        }
    };
    let status = resp.status();
    if !status.is_success() {
        let code = status.as_u16();
        let retry_after_ms = parse_retry_after_ms(resp.headers());
        let text = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(TransportError::cancelled()),
            t = resp.text() => t.unwrap_or_default(),
        };
        let snippet: String = text.chars().take(512).collect();
        let mut err = TransportError::new(Some(code), snippet, retryable_status(code));
        err.retry_after_ms = retry_after_ms;
        return Err(err);
    }
    let mut parser = SseParser::new();
    loop {
        if cancel.is_cancelled() {
            return Err(TransportError::cancelled());
        }
        let chunk = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(TransportError::cancelled()),
            result = tokio::time::timeout(Duration::from_secs(120), resp.chunk()) => result,
        };
        match chunk {
            Err(_) => {
                return Err(TransportError::new(
                    None,
                    "stream idle timeout".to_owned(),
                    true,
                ));
            }
            Ok(Err(e)) => {
                if cancel.is_cancelled() {
                    return Err(TransportError::cancelled());
                }
                return Err(TransportError::new(
                    None,
                    format!("stream failed: {e}"),
                    true,
                ));
            }
            Ok(Ok(None)) => break,
            Ok(Ok(Some(bytes))) => {
                parser.feed(&bytes, |ev| on_event(&ev));
            }
        }
    }
    parser.finish(|ev| on_event(&ev));
    Ok(())
}
