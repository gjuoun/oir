//! SQLite event-tree store (owner: OIR-13 / M1-T2; batch writer OIR-77d).
//!
//! Event-sourced session tree in SQLite. Every event is an immutable
//! row with a leased integer id and a per-session leased seq; a
//! session's 'head' names the leaf the next append hangs off, and
//! rewinding only moves the head so nothing is ever deleted. Session
//! aggregates (n_events, token/cost totals, updated_ns, head_seq) are
//! maintained by the flusher in the flush transaction, together with
//! the `jobs` projection (one row per agent_spawn/peer_spawn/bash_job
//! event, status replayed from `job_ref` appends).
//!
//! A Store wraps one rusqlite Connection behind one shared state mutex:
//! clones are cheap handles onto the same connection, policy state and
//! background flusher thread (the daemon shares one Store across
//! sessions, OIR-73). Appends are buffered in memory and written in one
//! SQLite transaction by the flusher: a dynamic timer (min 2ms, max
//! 50ms, queue depth cap 64) decides when; reads merge pending events
//! so read-your-writes holds without a flush. [Store::flush] forces a
//! write and the last handle drop flushes best-effort. Id/seq lease
//! renewal happens only inside the flush transaction, before any
//! leased number becomes visible.
//!
//! Crash window: after a '-p' run returns, that turn's events are
//! durable (run_session calls flush); SIGKILL loses only unflushed
//! pending events (at most the max timer delay or the current
//! unfinished turn's events). Unused lease tails become permanent
//! holes; numbers are never reissued.
//!
//! # Public API
//!
//! - [Store::open] / [Store::open_with_profile] — open/create the
//!   database at user_version 2 (fresh DDL includes `sessions.profile`,
//!   OIR-191): version 0 creates, 2 reopens, and a legacy v7 (≤0.0.14)
//!   store auto-migrates to v2 in one atomic temp-file replace
//!   (OIR-198; `open_with_profile` records the active config profile on
//!   every migrated session row); any other version is refused.
//! - Profile lookups without opening a Store: [`session_profile_in_db`],
//!   [`latest_profile_for_cwd_in_db`] (read-only, existing files only).
//! - Sessions: [Store::create_session], [Store::get_session],
//!   [Store::latest_session_for_cwd], [Store::list_sessions],
//!   [Store::set_title].
//! - Events: [Store::append] (buffered + atomic head move),
//!   [Store::flush], [Store::path], [Store::head_path],
//!   [Store::events_after_seq], [Store::events_after_id],
//!   [Store::set_head].
//! - Jobs projection: [Store::jobs_for_root] (spawn rows maintained by
//!   the flusher in the flush transaction; `rebuild_jobs` replays the
//!   log into the same shape after manual surgery).
//! - Event hub + history (OIR-189): [Store::hub] / [Store::subscribe]
//!   broadcast every event after its flush transaction commits (Run and
//!   detached appends alike); [Store::subscribe_since] merges seq
//!   backfill with the live stream; [Store::session_summary],
//!   [Store::history_events] and [Store::job_tree] are the read-only
//!   history interfaces for the HTTP layer.
//! - Blobs: [Store::put_blob], [Store::get_blob] (SHA-256 keyed).
//!
//! Types: [Event], [SessionInfo], [SessionOptions], [AppendOptions],
//! [JobInfo], [StoreError], [EventHub], [HubReceiver], [SinceSeqStream],
//! [SessionSummary], [EventsPage], [HistoryCursor], [JobTree].

#[cfg(test)]
use std::ops::{Deref, DerefMut};
use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard, PoisonError};

#[cfg(test)]
use rusqlite::Connection;

mod batch;
mod blobs;
mod error;
mod events;
mod flush;
mod history;
mod hub;
mod jobs;
mod leases;
mod mark;
mod migrate;
mod migrate_jobs;
mod migrate_map;
mod migrate_write;
mod open;
mod profile_lookup;
mod resume;
mod rows;
mod schema;
mod sessions;
mod template;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/store/tests/mod.rs"]
mod tests;
mod types;
mod writer;

pub use error::StoreError;
pub use history::{EventsPage, HistoryCursor, JobTree, JobTreeNode, SessionSummary};
pub use hub::{EventHub, HUB_CAPACITY, HubReceiver, HubRecvError};
pub(crate) use open::warmup;
pub use profile_lookup::{
    latest_profile_created_in_db, latest_profile_for_cwd_in_db, session_profile_in_db,
};
pub use resume::{ResumeError, SinceSeqStream};
pub use types::{AppendOptions, Event, HeadMark, JobInfo, SessionInfo, SessionOptions};

/// Session tree store over one shared SQLite connection. Cloning shares
/// the connection, pending queue and flusher thread; a fresh connection
/// is one [Store::open].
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
    /// Identity of the shared connection (equal across clones; tests).
    #[cfg(test)]
    pub(crate) fn identity(&self) -> usize {
        Arc::as_ptr(&self.inner) as usize
    }

    /// Locks the shared state, flushing pending appends first so a raw
    /// connection reader (tests) sees every buffered write.
    #[cfg(test)]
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
#[cfg(test)]
pub(crate) struct ConnGuard<'a> {
    state: MutexGuard<'a, batch::State>,
}

#[cfg(test)]
impl Deref for ConnGuard<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.state.conn
    }
}

#[cfg(test)]
impl DerefMut for ConnGuard<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        &mut self.state.conn
    }
}
