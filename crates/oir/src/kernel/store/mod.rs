//! SQLite event-tree store (owner: OIR-13 / M1-T2).
//!
//! Event-sourced session tree in SQLite, aligned with oi `src/Store.zig` /
//! `src/sqlite.zig`. Every event is an immutable row; a session's `head`
//! names the leaf the next append hangs off, and rewinding only moves the
//! head so nothing is ever deleted.
//!
//! A `Store` wraps a single `rusqlite::Connection`: write methods take
//! `&mut self`, reads take `&self`, and callers use it from one thread.
//!
//! # Public API
//!
//! - [`Store::open`] — open/create the database, apply the schema and run
//!   the `user_version` migrations (v1..v4, matching oi).
//! - Sessions: [`Store::create_session`], [`Store::get_session`],
//!   [`Store::list_sessions`], [`Store::set_title`].
//! - Events: [`Store::append`] (insert + atomic head move),
//!   [`Store::path`], [`Store::head_path`], [`Store::set_head`].
//! - Blobs: [`Store::put_blob`], [`Store::get_blob`] (SHA-256 keyed).
//!
//! Types: [`Event`], [`SessionInfo`], [`SessionOptions`], [`AppendOptions`],
//! [`StoreError`].

use rusqlite::Connection;

mod blobs;
mod error;
mod events;
mod open;
mod rows;
mod schema;
mod sessions;
#[cfg(test)]
mod tests;
mod types;

pub use error::StoreError;
pub use types::{AppendOptions, Event, SessionInfo, SessionOptions};

/// Session tree store over one SQLite connection.
#[derive(Debug)]
pub struct Store {
    conn: Connection,
}
