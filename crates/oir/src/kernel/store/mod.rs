//! SQLite event-tree store (owner: OIR-13 / M1-T2; batch writer OIR-77d).
//!
//! Event-sourced session tree in SQLite, aligned with oi 'src/Store.zig' /
//! 'src/sqlite.zig'. Every event is an immutable row; a session's 'head'
//! names the leaf the next append hangs off, and rewinding only moves the
//! head so nothing is ever deleted.
//!
//! A Store wraps one rusqlite Connection behind one shared state mutex:
//! clones are cheap handles onto the same connection, policy state and
//! background flusher thread (the daemon shares one Store across sessions,
//! OIR-73). Appends are buffered in memory and written in one SQLite
//! transaction by the flusher: a dynamic timer (min 2ms, max 50ms, step 4ms,
//! queue depth cap 64) decides when; reads merge pending events so
//! read-your-writes holds without a flush. [Store::flush] forces a write and
//! the last handle drop flushes best-effort.
//!
//! Crash window: after a '-p' run returns, that turn's events are durable
//! (run_session calls flush); SIGKILL loses only unflushed pending events
//! (at most the max timer delay or the current unfinished turn's events).
//!
//! # Public API
//!
//! - [Store::open] — open/create the database, apply the schema and run
//!   the user_version migrations (v1..v5, matching oi plus the cwd index).
//! - Sessions: [Store::create_session], [Store::get_session],
//!   [Store::latest_session_for_cwd], [Store::list_sessions], [Store::set_title].
//! - Events: [Store::append] (buffered + atomic head move),
//!   [Store::flush], [Store::path], [Store::head_path], [Store::set_head].
//! - Blobs: [Store::put_blob], [Store::get_blob] (SHA-256 keyed).
//!
//! Types: [Event], [SessionInfo], [SessionOptions], [AppendOptions],
//! [StoreError].

use std::ops::{Deref, DerefMut};
use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard, PoisonError};

use rusqlite::Connection;

mod batch;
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
mod writer;

pub use error::StoreError;
pub use types::{AppendOptions, Event, SessionInfo, SessionOptions};

/// Session tree store over one shared SQLite connection. Cloning shares the
/// connection, pending queue and flusher thread; a fresh connection is one
/// Store::open.
pub struct Store {
    inner: Arc<batch::Inner>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

impl Clone for Store {
    fn clone(&self) -> Self {
        self.inner.handles.fetch_add(1, Ordering::SeqCst);
        Store {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        if self.inner.handles.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.inner.shutdown();
        }
    }
}

impl Store {
    /// Locks the shared state, flushing pending appends first so a raw
    /// connection reader (tests and migration) sees every buffered write.
    pub(crate) fn lock_conn(&self) -> ConnGuard<'_> {
        let mut state = self.lock_state();
        let _ = state.flush_locked();
        ConnGuard { state }
    }

    fn lock_state(&self) -> MutexGuard<'_, batch::State> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Guard over the shared state that derefs to the SQLite connection.
pub(crate) struct ConnGuard<'a> {
    state: MutexGuard<'a, batch::State>,
}

impl Deref for ConnGuard<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.state.conn
    }
}

impl DerefMut for ConnGuard<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        &mut self.state.conn
    }
}
