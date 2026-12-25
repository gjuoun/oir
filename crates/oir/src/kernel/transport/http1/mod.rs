//! Minimal HTTP/1.1 client for plain http:// endpoints (OIR-80).
//!
//! Local / plain-http providers do not need TLS, connection pooling or a full
//! HTTP stack. One request = one socket, a small read buffer, the request body
//! dropped as soon as it is written, Connection: close framing and support for
//! Content-Length, Transfer-Encoding: chunked and close-delimited responses.
//! Keeps the per-in-flight-subagent footprint small.

mod body;
mod net;

use tokio_util::sync::CancellationToken;

use super::StreamRequest;
use super::error::TransportError;
use super::sse::SseParser;
use net::{read_head, write_all};

/// POST req over plain HTTP/1.1, feeding SSE events into on_event.
pub(super) async fn post_stream(
    req: StreamRequest,
    cancel: &CancellationToken,
    mut on_event: impl FnMut(&super::SseEvent),
) -> Result<(), TransportError> {
    let StreamRequest { url, headers, body } = req;
    let (authority, host, port, path) = net::parse_url(&url)?;
    let mut sock = net::connect(&host, port, cancel).await?;
    let _ = sock.set_nodelay(true);

    let mut head = format!(
        "POST {path} HTTP/1.1\r\nHost: {authority}\r\nContent-Length: {}\r\nConnection: close\r\n",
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
    if !(200..300).contains(&resp.status) {
        let text = body::read_error_body(&mut sock, &mut rbuf, leftover, &resp, cancel).await;
        let snippet: String = String::from_utf8_lossy(&text).chars().take(512).collect();
        let retryable = super::error::retryable_status(resp.status);
        let mut err = TransportError::new(Some(resp.status), snippet, retryable);
        err.retry_after_ms = resp.retry_after_ms;
        return Err(err);
    }
    let mut parser = SseParser::new();
    body::stream_body(
        &mut sock,
        &mut rbuf,
        &resp,
        leftover,
        &mut parser,
        cancel,
        &mut on_event,
    )
    .await?;
    parser.finish(|ev| on_event(&ev));
    Ok(())
}
