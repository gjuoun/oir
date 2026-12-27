//! Minimal HTTP/1.1 client for LLM and MCP endpoints (OIR-80 / OIR-130a).
//!
//! One request = one socket, a small read buffer, the request body dropped as
//! soon as it is written, Connection: close framing and support for
//! Content-Length, Transfer-Encoding: chunked and close-delimited responses.
//! Plain http:// works in every build; https:// adds a TLS layer over tokio +
//! rustls (ring provider, embedded webpki roots) when the `tls` feature is on.

mod body;
mod collect;
mod net;
#[cfg(feature = "tls")]
mod tls;

use tokio_util::sync::CancellationToken;

use super::StreamRequest;
use super::error::TransportError;
use super::sse::SseParser;
use net::{read_head, write_all};

pub(crate) use collect::get as get_buffered;
#[cfg(feature = "tls")]
pub(crate) use collect::post as post_buffered;
pub(crate) use collect::{CollectError, Collected};

/// POST req over HTTP/1.1, feeding SSE events into on_event.
pub(crate) async fn post_stream(
    req: StreamRequest,
    cancel: &CancellationToken,
    mut on_event: impl FnMut(&super::SseEvent),
) -> Result<(), TransportError> {
    let StreamRequest { url, headers, body } = req;
    let parsed = net::parse_url(&url)?;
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
    let head = build_head("POST", &parsed, &headers, body.len());
    drop(headers);
    let mut sock = net::connect(&parsed, cancel).await?;
    let mut rbuf = vec![0u8; net::READ_BUF];
    write_all(sock.as_mut(), head.as_bytes(), &body, cancel).await?;
    drop(head);
    drop(body);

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
    head.push_str("Connection: close\r\n");
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("host")
            || name.eq_ignore_ascii_case("content-length")
            || name.eq_ignore_ascii_case("connection")
            || name.eq_ignore_ascii_case("user-agent")
        {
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
