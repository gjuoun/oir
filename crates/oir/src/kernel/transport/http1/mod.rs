//! Minimal HTTP/1.1 client for http:// and (with `tls`) https:// endpoints.
//!
//! One request = one socket, a small read buffer, the request body dropped
//! as soon as it is written, Connection: close framing and support for
//! Content-Length, Transfer-Encoding: chunked and close-delimited responses.
//! Keeps the per-in-flight-subagent footprint small.

mod body;
mod net;
#[cfg(feature = "tls")]
mod tls;

use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::StreamRequest;
use super::error::TransportError;
use super::sse::SseParser;
use net::{Head, Stream, read_head, write_all};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

#[cfg(feature = "tls")]
pub(crate) struct HttpResponse {
    pub(crate) status: u16,
    pub(crate) content_type: String,
    pub(crate) session_id: Option<String>,
    pub(crate) body: Vec<u8>,
}

#[cfg(feature = "tls")]
pub(super) fn warm() -> Result<(), String> {
    tls::warm()
}

async fn with_timeout<T>(
    timeout: Duration,
    cancel: &CancellationToken,
    message: &str,
    work: impl std::future::Future<Output = Result<T, TransportError>>,
) -> Result<T, TransportError> {
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(TransportError::cancelled()),
        result = tokio::time::timeout(timeout, work) => match result {
            Err(_) => Err(TransportError::new(None, message.to_owned(), true)),
            Ok(result) => result,
        }
    }
}

async fn send(
    req: StreamRequest,
    cancel: &CancellationToken,
) -> Result<(Stream, Head, Vec<u8>), TransportError> {
    let StreamRequest { url, headers, body } = req;
    let parsed = net::parse_url(&url)?;
    let mut sock = net::connect(&parsed, cancel).await?;

    let mut head = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        parsed.path,
        parsed.authority,
        body.len()
    );
    for (name, value) in &headers {
        if name.eq_ignore_ascii_case("host")
            || name.eq_ignore_ascii_case("content-length")
            || name.eq_ignore_ascii_case("connection")
        {
            continue;
        }
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    drop(headers);
    let mut rbuf = vec![0u8; net::READ_BUF];
    write_all(&mut sock, head.as_bytes(), &body, cancel).await?;
    drop(head);
    drop(body);

    let mut leftover = Vec::new();
    let resp = read_head(&mut sock, &mut rbuf, &mut leftover, cancel).await?;
    Ok((sock, resp, leftover))
}

/// POST req over HTTP/1.1 (+ TLS when enabled), feeding SSE events into on_event.
pub(super) async fn post_stream(
    req: StreamRequest,
    cancel: &CancellationToken,
    mut on_event: impl FnMut(&super::SseEvent),
) -> Result<(), TransportError> {
    let (mut sock, resp, leftover) = with_timeout(
        REQUEST_TIMEOUT,
        cancel,
        "request timed out",
        send(req, cancel),
    )
    .await?;
    if !(200..300).contains(&resp.status) {
        let mut rbuf = vec![0u8; net::READ_BUF];
        let text = body::read_error_body(&mut sock, &mut rbuf, leftover, &resp, cancel).await;
        let snippet: String = String::from_utf8_lossy(&text).chars().take(512).collect();
        let retryable = super::error::retryable_status(resp.status);
        let mut err = TransportError::new(Some(resp.status), snippet, retryable);
        err.retry_after_ms = resp.retry_after_ms;
        return Err(err);
    }
    let mut rbuf = vec![0u8; net::READ_BUF];
    let mut parser = SseParser::new();
    body::stream_body(&mut sock, &mut rbuf, &resp, leftover, cancel, |chunk| {
        parser.feed(chunk, |ev| on_event(&ev));
    })
    .await?;
    parser.finish(|ev| on_event(&ev));
    Ok(())
}

/// POST req and collect the full response (used by the MCP HTTP transport).
#[cfg(feature = "tls")]
pub(crate) async fn post(
    req: StreamRequest,
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<HttpResponse, TransportError> {
    let message = format!("timed out after {}s", timeout.as_secs());
    let (mut sock, head, leftover) =
        with_timeout(timeout, cancel, &message, send(req, cancel)).await?;
    let mut rbuf = vec![0u8; net::READ_BUF];
    let read_message = format!("timed out after {}s reading response", timeout.as_secs());
    let body = with_timeout(
        timeout,
        cancel,
        &read_message,
        body::read_body(&mut sock, &mut rbuf, &head, leftover, cancel),
    )
    .await?;
    Ok(HttpResponse {
        status: head.status,
        content_type: head.header("content-type").unwrap_or("").to_owned(),
        session_id: head.header("mcp-session-id").map(str::to_owned),
        body,
    })
}
