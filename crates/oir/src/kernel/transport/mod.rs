//! HTTP + SSE transport (owner: OIR-14 / M1-T3).
//!
//! Incremental SSE parser ported from probes/sse, plus a minimal HTTP/1.1
//! streaming POST (plain TCP, or TLS via rustls when the `tls` feature is on).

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
pub(crate) use http1::{CollectError, Collected, post_buffered};
pub use post::{post_stream, warm_client};
pub use sse::{SseEvent, SseParser};
