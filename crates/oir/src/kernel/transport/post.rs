use tokio_util::sync::CancellationToken;

#[cfg(feature = "tls")]
use std::sync::OnceLock;
#[cfg(feature = "tls")]
use std::time::Duration;

#[cfg(feature = "tls")]
static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();

#[cfg(feature = "tls")]
fn client_result() -> &'static Result<reqwest::Client, String> {
    CLIENT.get_or_init(|| {
        // reqwest is built with `rustls-no-provider`: a crypto provider must be the
        // process default before a Client is built (reqwest reads
        // `CryptoProvider::get_default()` first). ring is the deliberate choice
        // (smaller binary, OIR-103); rustls deprecates it only for lacking
        // post-quantum algorithms. A repeat call returns Err: already installed.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| e.to_string())
    })
}

/// Builds the shared process-level HTTP client once (daemon startup warm-up).
#[cfg(feature = "tls")]
pub fn warm_client() -> Result<(), String> {
    client_result().as_ref().map(|_| ()).map_err(Clone::clone)
}

/// Without the `tls` feature there is no shared client to warm up.
#[cfg(not(feature = "tls"))]
pub fn warm_client() -> Result<(), String> {
    Ok(())
}

#[cfg(feature = "tls")]
fn shared_client() -> Result<&'static reqwest::Client, TransportError> {
    client_result()
        .as_ref()
        .map_err(|e| TransportError::new(None, format!("client build failed: {e}"), true))
}

use super::StreamRequest;
use super::error::TransportError;
#[cfg(feature = "tls")]
use super::error::{parse_retry_after_ms, retryable_status};
use super::sse::SseEvent;
#[cfg(feature = "tls")]
use super::sse::SseParser;

/// POST req as an SSE stream. Feeds every response chunk into an
/// SseParser and calls on_event per event; stops promptly on cancel.
/// Connect timeout 30s; per-chunk idle timeout 120s.
pub async fn post_stream(
    req: StreamRequest,
    cancel: &CancellationToken,
    on_event: impl FnMut(&SseEvent),
) -> Result<(), TransportError> {
    if req.url.starts_with("http://") {
        return super::http1::post_stream(req, cancel, on_event).await;
    }
    #[cfg(feature = "tls")]
    {
        return post_stream_tls(req, cancel, on_event).await;
    }
    #[cfg(not(feature = "tls"))]
    {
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

#[cfg(feature = "tls")]
async fn post_stream_tls(
    req: StreamRequest,
    cancel: &CancellationToken,
    mut on_event: impl FnMut(&SseEvent),
) -> Result<(), TransportError> {
    let client = shared_client()?;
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
