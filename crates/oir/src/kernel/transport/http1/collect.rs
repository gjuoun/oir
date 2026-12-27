//! Buffered request for non-streaming callers (MCP HTTP, model listing).

use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::kernel::transport::error::TransportError;

use super::body;
use super::build_head;
use super::net;

pub(crate) struct Collected {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

impl Collected {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug)]
pub(crate) enum CollectError {
    Timeout,
    ReadTimeout,
    Failed(String),
    ReadFailed(String),
}

/// POST and collect the whole response body. The request phase and the body
/// read each get their own `timeout`.
#[cfg(feature = "tls")]
pub(crate) async fn post(
    url: &str,
    headers: &[(String, String)],
    body_bytes: &[u8],
    timeout: Duration,
) -> Result<Collected, CollectError> {
    request("POST", url, headers, body_bytes, timeout).await
}

/// GET and collect the whole response body (model listing).
pub(crate) async fn get(
    url: &str,
    headers: &[(String, String)],
    timeout: Duration,
) -> Result<Collected, CollectError> {
    request("GET", url, headers, &[], timeout).await
}

async fn request(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body_bytes: &[u8],
    timeout: Duration,
) -> Result<Collected, CollectError> {
    let parsed = net::parse_url(url).map_err(|e| CollectError::Failed(e.message))?;
    let head_bytes = build_head(method, &parsed, headers, body_bytes.len());
    let cancel = CancellationToken::new();
    let send = async {
        let mut sock = net::connect(&parsed, &cancel).await?;
        net::write_all(sock.as_mut(), head_bytes.as_bytes(), body_bytes, &cancel).await?;
        let mut rbuf = vec![0u8; net::READ_BUF];
        let mut leftover = Vec::new();
        let head = net::read_head(sock.as_mut(), &mut rbuf, &mut leftover, &cancel).await?;
        Ok::<_, TransportError>((sock, rbuf, leftover, head))
    };
    let (mut sock, mut rbuf, leftover, head) = match tokio::time::timeout(timeout, send).await {
        Err(_) => return Err(CollectError::Timeout),
        Ok(Err(e)) => return Err(CollectError::Failed(e.message)),
        Ok(Ok(parts)) => parts,
    };
    let read = body::collect_body(sock.as_mut(), &mut rbuf, &head, leftover, &cancel);
    let bytes = match tokio::time::timeout(timeout, read).await {
        Err(_) => return Err(CollectError::ReadTimeout),
        Ok(Err(e)) => return Err(CollectError::ReadFailed(e.message)),
        Ok(Ok(bytes)) => bytes,
    };
    Ok(Collected {
        status: head.status,
        headers: head.headers,
        body: bytes,
    })
}
