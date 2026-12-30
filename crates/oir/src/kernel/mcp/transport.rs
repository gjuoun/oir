use std::time::Duration;

use serde_json::Value;

#[cfg(feature = "tls")]
use super::protocol::LIST_TIMEOUT;
use super::protocol::RequestError;
#[cfg(feature = "tls")]
use super::transport_http::HttpConn;
#[cfg(feature = "tls")]
use super::transport_sse::SseConn;
use super::transport_stdio::StdioConn;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct McpCaps {
    pub(super) tools: bool,
    pub(super) prompts: bool,
}

pub(super) struct Server {
    pub(super) name: String,
    pub(super) caps: McpCaps,
    pub(super) conn: tokio::sync::Mutex<ServerConn>,
}

// Pre-existing Stdio variant holds an 8 KiB BufReader; boxing it is out of scope for the HTTP leg.
#[allow(clippy::large_enum_variant)]
pub(super) enum ServerConn {
    Stdio(StdioConn),
    #[cfg(feature = "tls")]
    Http(HttpConn),
    #[cfg(feature = "tls")]
    Sse(SseConn),
}

impl ServerConn {
    pub(super) async fn request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RequestError> {
        match self {
            ServerConn::Stdio(conn) => conn.request(method, params, timeout).await,
            #[cfg(feature = "tls")]
            ServerConn::Http(conn) => conn.request(method, params, timeout).await,
            #[cfg(feature = "tls")]
            ServerConn::Sse(conn) => conn.request(method, params, timeout).await,
        }
    }

    pub(super) async fn notify(&mut self, method: &str) -> Result<(), RequestError> {
        match self {
            ServerConn::Stdio(conn) => conn.notify(method).await,
            #[cfg(feature = "tls")]
            ServerConn::Http(conn) => conn.notify(method).await,
            #[cfg(feature = "tls")]
            ServerConn::Sse(conn) => conn.notify(method).await,
        }
    }
}

/// Timeout used for fire-and-forget notifications on POST-based transports.
#[cfg(feature = "tls")]
pub(super) const fn notify_timeout() -> Duration {
    LIST_TIMEOUT
}
