//! HTTP + SSE transport (owner: OIR-14 / M1-T3).
//!
//! Incremental SSE parser ported from probes/sse, plus an HTTP/1.1 streaming
//! POST (TLS via tokio-rustls when the `tls` feature is enabled).

mod error;
mod http1;
mod post;
mod sse;
#[cfg(test)]
mod tests;

#[cfg(feature = "tls")]
pub use error::parse_retry_after_ms;
pub use error::{StreamRequest, TransportError};
#[cfg(feature = "tls")]
pub(crate) use http1::{HttpResponse, post as http_post};
pub use post::{post_stream, warm_client};
pub use sse::{SseEvent, SseParser};
