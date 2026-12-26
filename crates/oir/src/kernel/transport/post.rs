use tokio_util::sync::CancellationToken;

use super::StreamRequest;
use super::error::TransportError;
use super::sse::SseEvent;

/// Build the shared TLS client config once (daemon startup warm-up).
#[cfg(feature = "tls")]
pub fn warm_client() -> Result<(), String> {
    super::http1::warm_tls()
}

/// Without the `tls` feature there is no shared client to warm up.
#[cfg(not(feature = "tls"))]
pub fn warm_client() -> Result<(), String> {
    Ok(())
}

/// POST req as an SSE stream. Feeds every response chunk into an
/// SseParser and calls on_event per event; stops promptly on cancel.
/// Connect timeout 30s; per-chunk idle timeout 120s.
pub async fn post_stream(
    req: StreamRequest,
    cancel: &CancellationToken,
    on_event: impl FnMut(&SseEvent),
) -> Result<(), TransportError> {
    super::http1::post_stream(req, cancel, on_event).await
}
