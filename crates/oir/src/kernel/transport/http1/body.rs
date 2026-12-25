//! Response-body framing for the HTTP/1.1 transport: Content-Length,
//! chunked transfer-encoding and close-delimited streams.

use tokio_util::sync::CancellationToken;

use crate::kernel::transport::error::TransportError;

use super::net::{Framing, Head, Stream, find_crlf, read_some};

const ERROR_SNIPPET_CAP: usize = 4096;

/// Feed one successful response body into on_chunk according to its framing
/// (Content-Length, chunked, or until the server closes).
pub(super) async fn stream_body(
    sock: &mut Stream,
    rbuf: &mut [u8],
    head: &Head,
    leftover: Vec<u8>,
    cancel: &CancellationToken,
    mut on_chunk: impl FnMut(&[u8]),
) -> Result<(), TransportError> {
    match head.framing() {
        Framing::Length(mut remaining) => {
            let take = leftover.len().min(remaining);
            if take > 0 {
                on_chunk(&leftover[..take]);
            }
            remaining -= take;
            while remaining > 0 {
                let n = read_some(sock, rbuf, cancel).await?;
                if n == 0 {
                    return Err(TransportError::new(
                        None,
                        "stream failed: unexpected eof".to_owned(),
                        true,
                    ));
                }
                let take = n.min(remaining);
                on_chunk(&rbuf[..take]);
                remaining -= take;
            }
        }
        Framing::Chunked => {
            feed_chunked(sock, rbuf, leftover, cancel, &mut on_chunk).await?;
        }
        Framing::Eof => {
            if !leftover.is_empty() {
                on_chunk(&leftover);
            }
            loop {
                let n = read_some(sock, rbuf, cancel).await?;
                if n == 0 {
                    break;
                }
                on_chunk(&rbuf[..n]);
            }
        }
    }
    Ok(())
}

/// Read and return the complete response body according to its framing.
#[cfg(feature = "tls")]
pub(super) async fn read_body(
    sock: &mut Stream,
    rbuf: &mut [u8],
    head: &Head,
    leftover: Vec<u8>,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, TransportError> {
    let mut out = Vec::new();
    stream_body(sock, rbuf, head, leftover, cancel, |chunk| {
        out.extend_from_slice(chunk);
    })
    .await?;
    Ok(out)
}

async fn feed_chunked(
    sock: &mut Stream,
    rbuf: &mut [u8],
    leftover: Vec<u8>,
    cancel: &CancellationToken,
    on_chunk: &mut impl FnMut(&[u8]),
) -> Result<(), TransportError> {
    enum State {
        Size,
        Data(usize),
        Crlf,
        Done,
    }
    let bad = |msg: &str| TransportError::new(None, format!("stream failed: {msg}"), true);
    let mut buf = leftover;
    let mut state = State::Size;
    loop {
        loop {
            match state {
                State::Size => {
                    let Some(pos) = find_crlf(&buf) else {
                        break;
                    };
                    let line = String::from_utf8_lossy(&buf[..pos]);
                    let hex = line.split(';').next().unwrap_or("").trim();
                    let size = usize::from_str_radix(hex, 16).map_err(|_| bad("bad chunk size"))?;
                    buf.drain(..pos + 2);
                    if size == 0 {
                        state = State::Done;
                        break;
                    }
                    state = State::Data(size);
                }
                State::Data(rem) => {
                    if buf.is_empty() {
                        break;
                    }
                    let take = rem.min(buf.len());
                    on_chunk(&buf[..take]);
                    buf.drain(..take);
                    let left = rem - take;
                    state = if left == 0 {
                        State::Crlf
                    } else {
                        State::Data(left)
                    };
                }
                State::Crlf => {
                    if buf.len() < 2 {
                        break;
                    }
                    if &buf[..2] != b"\r\n" {
                        return Err(bad("bad chunk terminator"));
                    }
                    buf.drain(..2);
                    state = State::Size;
                }
                State::Done => break,
            }
        }
        if matches!(state, State::Done) {
            return Ok(());
        }
        let n = read_some(sock, rbuf, cancel).await?;
        if n == 0 {
            return Err(bad("unexpected eof"));
        }
        buf.extend_from_slice(&rbuf[..n]);
    }
}

/// Collect a bounded error-response body for the TransportError::message.
pub(super) async fn read_error_body(
    sock: &mut Stream,
    rbuf: &mut [u8],
    leftover: Vec<u8>,
    head: &Head,
    cancel: &CancellationToken,
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut remaining = match head.framing() {
        Framing::Length(n) => Some(n),
        _ => None,
    };
    let mut chunk = leftover;
    loop {
        if let Some(rem) = remaining {
            if rem == 0 {
                break;
            }
            let take = chunk.len().min(rem);
            out.extend_from_slice(&chunk[..take]);
            remaining = Some(rem - take);
        } else {
            out.extend_from_slice(&chunk);
        }
        if out.len() >= ERROR_SNIPPET_CAP {
            break;
        }
        match read_some(sock, rbuf, cancel).await {
            Ok(0) | Err(_) => break,
            Ok(n) => chunk = rbuf[..n].to_vec(),
        }
    }
    out.truncate(ERROR_SNIPPET_CAP);
    out
}
