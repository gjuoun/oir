//! URL parsing, connection setup and response-head parsing for the HTTP/1.1
//! client (plain http://, plus https:// with the `tls` feature).

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_util::sync::CancellationToken;

use crate::kernel::transport::error::TransportError;

pub(super) const READ_BUF: usize = 128;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const IDLE_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_HEAD: usize = 64 * 1024;

/// Any byte stream the HTTP/1.1 client can speak over (TCP or TLS).
pub(super) trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

pub(super) struct Url {
    pub(super) https: bool,
    pub(super) authority: String,
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) path: String,
}

pub(super) struct Head {
    pub(super) status: u16,
    pub(super) content_length: Option<usize>,
    pub(super) chunked: bool,
    pub(super) retry_after_ms: Option<u64>,
    pub(super) headers: Vec<(String, String)>,
}

pub(super) enum Framing {
    Length(usize),
    Chunked,
    Eof,
}

impl Head {
    pub(super) fn framing(&self) -> Framing {
        if self.chunked {
            Framing::Chunked
        } else if let Some(n) = self.content_length {
            Framing::Length(n)
        } else {
            Framing::Eof
        }
    }
}

pub(super) fn parse_url(url: &str) -> Result<Url, TransportError> {
    let bad = || TransportError::new(None, format!("request failed: bad url: {url}"), true);
    let (https, rest, default_port) = if let Some(r) = url.strip_prefix("http://") {
        (false, r, 80)
    } else if let Some(r) = url.strip_prefix("https://") {
        (true, r, 443)
    } else {
        return Err(bad());
    };
    let (authority, path) = match rest.find(['/', '?']) {
        Some(i) if rest.as_bytes()[i] == b'?' => (&rest[..i], format!("/{}", &rest[i..])),
        Some(i) => (&rest[..i], rest[i..].to_owned()),
        None => (rest, "/".to_owned()),
    };
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let end = v6.find(']').ok_or_else(bad)?;
        let tail = &v6[end + 1..];
        let port = match tail.strip_prefix(':') {
            Some(p) => p.parse::<u16>().map_err(|_| bad())?,
            None => default_port,
        };
        (v6[..end].to_owned(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        (h.to_owned(), p.parse::<u16>().map_err(|_| bad())?)
    } else {
        (authority.to_owned(), default_port)
    };
    if host.is_empty() {
        return Err(bad());
    }
    Ok(Url {
        https,
        authority: authority.to_owned(),
        host,
        port,
        path,
    })
}

pub(super) async fn connect(
    url: &Url,
    cancel: &CancellationToken,
) -> Result<Box<dyn Stream>, TransportError> {
    let host = url.host.clone();
    let port = url.port;
    let https = url.https;
    // Boxed: the attempt future is large (DNS + connect + TLS handshake
    // states); boxing keeps it out of the enclosing post_stream frame,
    // which stays alive for the whole response wait (per-session RSS).
    let attempt = Box::pin(async move {
        let addrs: Vec<SocketAddr> = match host.parse::<IpAddr>() {
            Ok(ip) => vec![SocketAddr::new(ip, port)],
            Err(_) => tokio::net::lookup_host((host.as_str(), port))
                .await
                .map_err(|e| format!("resolve {host}: {e}"))?
                .collect(),
        };
        let mut last = format!("no address for {host}");
        for addr in addrs {
            match TcpStream::connect(addr).await {
                Ok(sock) => {
                    let _ = sock.set_nodelay(true);
                    if https {
                        #[cfg(feature = "tls")]
                        {
                            return super::tls::connect(sock, &host).await;
                        }
                        #[cfg(not(feature = "tls"))]
                        {
                            let _ = sock;
                            return Err("https requires the `tls` feature".to_owned());
                        }
                    }
                    return Ok(Box::new(sock) as Box<dyn Stream>);
                }
                Err(e) => last = e.to_string(),
            }
        }
        Err(last)
    });
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(TransportError::cancelled()),
        result = tokio::time::timeout(CONNECT_TIMEOUT, attempt) => match result {
            Err(_) => Err(TransportError::new(None, "request timed out".to_owned(), true)),
            Ok(Err(e)) => Err(TransportError::new(None, format!("request failed: {e}"), true)),
            Ok(Ok(sock)) => Ok(sock),
        }
    }
}

pub(super) async fn write_all(
    sock: &mut dyn Stream,
    head: &[u8],
    body: &[u8],
    cancel: &CancellationToken,
) -> Result<(), TransportError> {
    let write = async {
        sock.write_all(head)
            .await
            .map_err(|e| format!("request failed: {e}"))?;
        sock.write_all(body)
            .await
            .map_err(|e| format!("request failed: {e}"))?;
        sock.flush()
            .await
            .map_err(|e| format!("request failed: {e}"))
    };
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(TransportError::cancelled()),
        result = tokio::time::timeout(IDLE_TIMEOUT, write) => match result {
            Err(_) => Err(TransportError::new(None, "request timed out".to_owned(), true)),
            Ok(Err(e)) => Err(TransportError::new(None, e, true)),
            Ok(Ok(())) => Ok(()),
        }
    }
}

pub(super) async fn read_some(
    sock: &mut dyn Stream,
    rbuf: &mut [u8],
    cancel: &CancellationToken,
) -> Result<usize, TransportError> {
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(TransportError::cancelled()),
        result = tokio::time::timeout(IDLE_TIMEOUT, sock.read(rbuf)) => match result {
            Err(_) => Err(TransportError::new(None, "stream idle timeout".to_owned(), true)),
            Ok(Ok(n)) => Ok(n),
            Ok(Err(e)) => {
                if cancel.is_cancelled() {
                    Err(TransportError::cancelled())
                } else {
                    Err(TransportError::new(None, format!("stream failed: {e}"), true))
                }
            }
        }
    }
}

pub(super) fn find_headers_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

pub(super) fn find_crlf(buf: &[u8]) -> Option<usize> {
    buf.windows(2).position(|w| w == b"\r\n")
}

fn parse_head(block: &[u8]) -> Result<Head, TransportError> {
    let bad = || TransportError::new(None, "stream failed: bad response head".to_owned(), true);
    let text = String::from_utf8_lossy(block);
    let mut lines = text.split("\r\n");
    let status_line = lines.next().ok_or_else(bad)?;
    let mut parts = status_line.split_whitespace();
    if !parts.next().is_some_and(|p| p.starts_with("HTTP/")) {
        return Err(bad());
    }
    let status = parts
        .next()
        .and_then(|p| p.parse::<u16>().ok())
        .ok_or_else(bad)?;
    let mut head = Head {
        status,
        content_length: None,
        chunked: false,
        retry_after_ms: None,
        headers: Vec::new(),
    };
    let mut retry_after_secs: Option<u64> = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        head.headers.push((name.to_owned(), value.to_owned()));
        if name.eq_ignore_ascii_case("content-length") {
            head.content_length = Some(value.parse::<usize>().map_err(|_| bad())?);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            head.chunked = value
                .split(',')
                .any(|t| t.trim().eq_ignore_ascii_case("chunked"));
        } else if name.eq_ignore_ascii_case("retry-after-ms") {
            head.retry_after_ms = value.parse::<u64>().ok();
        } else if name.eq_ignore_ascii_case("retry-after") {
            retry_after_secs = value.parse::<u64>().ok();
        }
    }
    if head.retry_after_ms.is_none() {
        head.retry_after_ms = retry_after_secs.map(|s| s.saturating_mul(1000));
    }
    Ok(head)
}

pub(super) async fn read_head(
    sock: &mut dyn Stream,
    rbuf: &mut [u8],
    leftover: &mut Vec<u8>,
    cancel: &CancellationToken,
) -> Result<Head, TransportError> {
    let mut buf: Vec<u8> = Vec::new();
    loop {
        if let Some(pos) = find_headers_end(&buf) {
            let head = parse_head(&buf[..pos])?;
            let rest = buf[pos + 4..].to_vec();
            if (100..200).contains(&head.status) && head.status != 101 {
                buf = rest;
                continue;
            }
            *leftover = rest;
            return Ok(head);
        }
        if buf.len() > MAX_HEAD {
            return Err(TransportError::new(
                None,
                "stream failed: response headers too large".to_owned(),
                true,
            ));
        }
        let n = read_some(sock, rbuf, cancel).await?;
        if n == 0 {
            return Err(TransportError::new(
                None,
                "stream failed: connection closed before response headers".to_owned(),
                true,
            ));
        }
        buf.extend_from_slice(&rbuf[..n]);
    }
}
