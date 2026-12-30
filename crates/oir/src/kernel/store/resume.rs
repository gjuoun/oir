//! `since_seq` resume primitive (OIR-189): history backfill merged
//! with the live hub stream, deduplicated by per-session `seq`.
//!
//! Construction order is the correctness core: the hub subscription is
//! created **before** history is read from the store
//! (`events_after_seq(sid, since, ..)` = `seq > since`, merging the
//! pending overlay). Events flushed in between sit in both the backfill
//! and the live ring; delivery filters `seq <= highest_seen`, so the
//! merged stream is in seq order with no duplicates and no gaps as
//! long as the flusher keeps committing. After creation the stream
//! yields the backfill first, then live events for the one session;
//! other sessions' events are filtered out. If the live ring lags, the
//! stream silently re-reads `seq > highest_seen` from the store and
//! continues from there instead of surfacing a loss.

use std::collections::VecDeque;

use super::Store;
use super::StoreError;
use super::hub::{HubReceiver, HubRecvError};
use super::types::Event;

/// Failure of a [`SinceSeqStream`] read.
#[derive(Debug)]
pub enum ResumeError {
    /// Every hub sender is gone (all `Store` clones dropped) and no
    /// backfill/live event remains.
    Closed,
    /// Store read failed while (re)building the backfill.
    Store(StoreError),
}

impl std::fmt::Display for ResumeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResumeError::Closed => write!(f, "resume stream closed"),
            ResumeError::Store(e) => write!(f, "resume stream store error: {e}"),
        }
    }
}

impl std::error::Error for ResumeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ResumeError::Closed => None,
            ResumeError::Store(e) => Some(e),
        }
    }
}

impl From<StoreError> for ResumeError {
    fn from(e: StoreError) -> Self {
        ResumeError::Store(e)
    }
}

impl Store {
    /// Opens a `since_seq` resume stream for one session: subscribes
    /// to the hub first, then backfills `seq > since_seq` from the
    /// store. The returned stream yields each event with
    /// `seq > since_seq` exactly once, in seq order (backfill, then
    /// live, deduplicated by seq).
    pub fn subscribe_since(&self, sid: &str, since_seq: i64) -> Result<SinceSeqStream, StoreError> {
        // 1) Subscribe BEFORE reading history: anything committed
        //    during the read lands in the live ring as well.
        let live = self.inner.hub.subscribe();
        // 2) Resolve the canonical id (prefixes accepted) and backfill.
        let canonical = self
            .get_session(sid)?
            .map_or_else(|| sid.to_string(), |s| s.id);
        let history = self.events_after_seq(&canonical, since_seq, usize::MAX)?;
        Ok(SinceSeqStream {
            store: self.clone(),
            live,
            buffered: history.into(),
            session_id: canonical,
            seen_seq: since_seq,
        })
    }
}

/// Backfill + live stream for one session, deduplicated by `seq`.
pub struct SinceSeqStream {
    store: Store,
    live: HubReceiver,
    buffered: VecDeque<Event>,
    session_id: String,
    seen_seq: i64,
}

impl SinceSeqStream {
    /// Canonical session this stream follows.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Cursor `(session_id, seq)`: the highest seq delivered (or the
    /// `since_seq` the stream was opened with). Pass it back to
    /// `subscribe_since` to resume later.
    pub fn cursor(&self) -> (String, i64) {
        (self.session_id.clone(), self.seen_seq)
    }

    /// The highest seq delivered so far.
    pub fn seen_seq(&self) -> i64 {
        self.seen_seq
    }

    /// Waits for the next event (`seq > seen`) of this session.
    pub async fn next_event(&mut self) -> Result<Event, ResumeError> {
        loop {
            if let Some(ev) = self.pop_buffered() {
                return Ok(ev);
            }
            match self.live.recv().await {
                Ok(ev) => {
                    if self.accept(&ev) {
                        self.seen_seq = ev.seq;
                        return Ok(ev);
                    }
                }
                Err(HubRecvError::Lagged(_)) => self.refill()?,
                Err(HubRecvError::Closed) => return Err(ResumeError::Closed),
                Err(HubRecvError::Empty) => unreachable!("async recv never yields Empty"),
            }
        }
    }

    /// Non-blocking next event: `Ok(None)` when neither backfill nor
    /// live ring currently holds one for this session.
    pub fn try_next(&mut self) -> Result<Option<Event>, ResumeError> {
        loop {
            if let Some(ev) = self.pop_buffered() {
                return Ok(Some(ev));
            }
            match self.live.try_recv() {
                Ok(ev) => {
                    if self.accept(&ev) {
                        self.seen_seq = ev.seq;
                        return Ok(Some(ev));
                    }
                }
                Err(HubRecvError::Lagged(_)) => {
                    self.refill()?;
                    if self.buffered.is_empty() {
                        return Ok(None);
                    }
                }
                Err(HubRecvError::Empty) => return Ok(None),
                Err(HubRecvError::Closed) => return Err(ResumeError::Closed),
            }
        }
    }

    fn pop_buffered(&mut self) -> Option<Event> {
        while let Some(ev) = self.buffered.pop_front() {
            if ev.seq > self.seen_seq {
                self.seen_seq = ev.seq;
                return Some(ev);
            }
        }
        None
    }

    /// Live events this stream still owes its caller: same session
    /// and not already delivered from the backfill.
    fn accept(&self, ev: &Event) -> bool {
        ev.session_id == self.session_id && ev.seq > self.seen_seq
    }

    /// Re-reads the gap past the newest buffered event (or `seen`) after a
    /// lag from the store, so pending backfill is never duplicated.
    fn refill(&mut self) -> Result<(), ResumeError> {
        let floor = self
            .buffered
            .back()
            .map_or(self.seen_seq, |e| e.seq.max(self.seen_seq));
        let history = self
            .store
            .events_after_seq(&self.session_id, floor, usize::MAX)?;
        self.buffered.extend(history);
        Ok(())
    }
}
