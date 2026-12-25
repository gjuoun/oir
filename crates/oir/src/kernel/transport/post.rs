use tokio_util::sync::CancellationToken;

use super::StreamRequest;
use super::error::TransportError;
use super::sse::SseEvent;

/// Builds the shared process-level HTTP client once (daemon startup warm-up).
pub fn warm_client() -> Result<(), String> {
    #[cfg(feature = "tls")]
    {
        super::http1::warm()
    }
    #[cfg(not(feature = "tls"))]
    {
        Ok(())
    }
}

/// POST req as an SSE stream. Feeds every response chunk into an
/// SseParser and calls on_event per event; stops promptly on cancel.
/// Connect timeout 30s; per-request/chunk idle timeout 120s.
pub async fn post_stream(
    req: StreamRequest,
    cancel: &CancellationToken,
    on_event: impl FnMut(&SseEvent),
) -> Result<(), TransportError> {
    #[cfg(feature = "tls")]
    {
        super::http1::post_stream(req, cancel, on_event).await
    }
    #[cfg(not(feature = "tls"))]
    {
        if req.url.starts_with("http://") {
            return super::http1::post_stream(req, cancel, on_event).await;
        }
        let _ = (cancel, on_event);
        Err(TransportError::new(
            None,
            format!(
                "https request to {} requires the `tls` feature (disabled in this build)",
                req.url
            ),
            false,
        ))
    }
}
