//! Daemon client/server for the default oir runtime mode (OIR-71).

pub mod bundle;
pub mod client;
pub mod connection;
mod fp;
pub mod http;
pub(crate) mod http_meta;
pub(crate) mod http_route;
pub mod http_server;
pub(crate) mod http_shapes;
pub(crate) mod http_stream;
pub(crate) mod http_wire;
pub mod paths;
mod preload;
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
mod spawn_cmd;
#[cfg(test)]
#[path = "../../../tests/unit/client/daemon/test_support.rs"]
pub(crate) mod test_support;
pub mod transport;
mod turn_helpers;
pub(crate) mod ui_assets;
