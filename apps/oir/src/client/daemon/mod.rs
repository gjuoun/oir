//! Daemon client/server for the default oir runtime mode (OIR-71).

pub mod bundle;
pub mod client;
pub mod connection;
pub mod http;
pub mod http_server;
pub(crate) mod http_shapes;
pub(crate) mod http_stream;
pub mod paths;
pub mod proto;
pub mod registry;
pub mod server;
pub mod session;
pub mod session_control;
pub mod session_finish;
pub mod session_lease;
pub mod session_run;
mod session_stop;
pub mod session_turn;
pub mod shared;
pub mod spawn;
#[cfg(test)]
pub(crate) mod test_support;
pub mod transport;
mod turn_helpers;
pub(crate) mod ui_assets;
