//! Minimal HTTP/1.1 client for LLM and MCP endpoints (OIR-80 / OIR-130a).
//!
//! One request = one socket, a small read buffer, the request body dropped as
//! soon as it is written, Connection: close framing and support for
//! Content-Length, Transfer-Encoding: chunked and close-delimited responses.
//! Plain http:// works in every build; https:// adds a TLS layer over tokio +
//! rustls (ring provider, embedded webpki roots) when the `tls` feature is on.

mod body;
#[cfg(feature = "tls")]
mod collect;
mod net;
#[cfg(feature = "tls")]
mod tls;

use tokio_util::sync::CancellationToken;

use super::StreamRequest;
use super::error::TransportError;
use super::sse::SseParser;
use net::{read_head, write_all};

#[cfg(feature = "tls")]
pub(crate) use collect::{CollectError, Collected, post as post_buffered};

/// POST req over HTTP/1.1, feeding SSE events into on_event.
pub(crate) async fn post_stream(
    req: StreamRequest,
    cancel: &CancellationToken,
    on_event: impl FnMut(&super::SseEvent),
) -> Result<(), TransportError> {
    let StreamRequest { url, headers, body } = req;
    stream("POST", &url, &headers, &body, cancel, on_event).await
}

/// GET over HTTP/1.1, feeding SSE events into on_event until the stream
/// ends (or cancel fires). Used by the legacy MCP HTTP+SSE transport.
#[cfg(feature = "tls")]
pub(crate) async fn get_stream(
    url: &str,
    headers: &[(String, String)],
    cancel: &CancellationToken,
    on_event: impl FnMut(&super::SseEvent),
) -> Result<(), TransportError> {
    stream("GET", url, headers, &[], cancel, on_event).await
}

async fn stream(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
    cancel: &CancellationToken,
    mut on_event: impl FnMut(&super::SseEvent),
) -> Result<(), TransportError> {
    let parsed = net::parse_url(url)?;
    #[cfg(not(feature = "tls"))]
    if parsed.https {
        return Err(TransportError::new(
            None,
            format!(
                "https request to {url} requires the `tls` feature (disabled in this build; rebuild with --features tls)"
            ),
            false,
        ));
    }
    let head = build_head(method, &parsed, headers, body.len());
    let mut sock = net::connect(&parsed, cancel).await?;
    let mut rbuf = vec![0u8; net::READ_BUF];
    write_all(sock.as_mut(), head.as_bytes(), body, cancel).await?;
    drop(head);

    let mut leftover = Vec::new();
    let resp = read_head(sock.as_mut(), &mut rbuf, &mut leftover, cancel).await?;
    if !(200..300).contains(&resp.status) {
        let text = body::read_error_body(sock.as_mut(), &mut rbuf, leftover, &resp, cancel).await;
        let snippet: String = String::from_utf8_lossy(&text).chars().take(512).collect();
        let retryable = super::error::retryable_status(resp.status);
        let mut err = TransportError::new(Some(resp.status), snippet, retryable);
        err.retry_after_ms = resp.retry_after_ms;
        return Err(err);
    }
    let mut parser = SseParser::new();
    // Boxed: stream_body's frame stays alive for the whole response
    // wait; boxing keeps it out of this frame (per-session RSS).
    Box::pin(body::stream_body(
        sock.as_mut(),
        &mut rbuf,
        &resp,
        leftover,
        &mut parser,
        cancel,
        &mut on_event,
    ))
    .await?;
    parser.finish(|ev| on_event(&ev));
    Ok(())
}

fn build_head(
    method: &str,
    parsed: &net::Url,
    headers: &[(String, String)],
    body_len: usize,
) -> String {
    let mut head = format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: oir/{}\r\n",
        parsed.path,
        parsed.authority,
        env!("CARGO_PKG_VERSION")
    );
    if method != "GET" || body_len > 0 {
        head.push_str(&format!("Content-Length: {body_len}\r\n"));
    }
    if method != "GET" {
        head.push_str("Connection: close\r\n");
    }
    for (name, value) in headers {
        let __i1 = name.eq_ignore_ascii_case("host")
            || name.eq_ignore_ascii_case("content-length")
            || name.eq_ignore_ascii_case("connection")
            || name.eq_ignore_ascii_case("user-agent");
        if __i1 {
            continue;
        }
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    head
}
