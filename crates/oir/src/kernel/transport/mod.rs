//! HTTP + SSE transport (owner: OIR-14 / M1-T3).
//!
//! Incremental SSE parser ported from probes/sse, plus a reqwest streaming
//! POST (step 4 of the plan appended below the parser).

mod error;
mod http1;
mod post;
mod sse;
#[cfg(test)]
mod tests;

#[cfg(feature = "tls")]
pub use error::parse_retry_after_ms;
pub use error::{StreamRequest, TransportError};
pub use post::{post_stream, warm_client};
pub use sse::{SseEvent, SseParser};
