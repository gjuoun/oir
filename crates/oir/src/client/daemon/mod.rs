//! Daemon client/server for the default oir runtime mode (OIR-71).

pub mod bundle;
pub mod client;
pub mod connection;
mod host_agent;
mod host_http;
mod host_http_rpc;
mod host_report;
mod host_round;
mod host_run;
mod host_session;
mod host_tokens;
mod host_tool;
mod host_update;
pub mod paths;
pub mod peer_host;
mod peer_round;
mod peer_turn;
pub mod proto;
pub mod server;
pub mod session;
pub mod session_control;
pub mod session_run;
pub mod session_turn;
pub mod shared;
pub mod spawn;
#[cfg(test)]
pub(crate) mod test_support;
pub mod transport;
