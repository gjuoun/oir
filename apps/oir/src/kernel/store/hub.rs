//! Kernel event hub (OIR-189): per-[`super::Store`] broadcast of events
//! that have entered the persistent stream.
//!
//! Publish point (chosen semantics): an event is published **after the
//! flush transaction commits** (see `flush_locked` in flush.rs), in
//! append order. A subscriber that receives an event can therefore
//! always re-read it with `events_after_seq`; an event whose flush
//! failed is never published. Every persistent append — Run/turn-loop
//! events and detached appends (subagent spawn/report, peer jobs,
//! background bash injection) — flows through `Store::append` and the
//! flusher, so all of them reach the hub regardless of the root-only
//! `TurnEvent` `emit_events` gate.
//!
//! Each subscriber owns an independent `tokio::sync::broadcast`
//! receiver over a ring of [`HUB_CAPACITY`] events. Publishing never
//! blocks and never fails for lack of receivers: with no subscriber (or
//! a dropped one) `send` is a no-op. A slow subscriber that falls
//! behind the ring gets [`HubRecvError::Lagged`] and resumes at the
//! oldest retained event; anything skipped can be re-read from the
//! store by `(session_id, seq)` cursor (`events_after_seq` /
//! `subscribe_since`). Dropping a receiver can neither abort nor block
//! the appending turn.

use std::fmt;

use tokio::sync::broadcast;

use super::Store;
use super::types::Event;

/// Per-subscriber ring capacity (events retained per receiver).
pub const HUB_CAPACITY: usize = 256;

/// Why a hub receive failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HubRecvError {
    /// This receiver fell behind: the ring discarded this many events.
    /// The next receive continues at the oldest retained event; re-read
    /// the gap via `events_after_seq` / `since_seq`.
    Lagged(u64),
    /// All hub senders are gone (every `Store` clone was dropped).
    Closed,
    /// `try_recv` on an empty ring (returned only by `try_recv`).
    Empty,
}

impl fmt::Display for HubRecvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HubRecvError::Lagged(n) => write!(f, "hub receiver lagged by {n} events"),
            HubRecvError::Closed => write!(f, "hub closed"),
            HubRecvError::Empty => write!(f, "hub receiver empty"),
        }
    }
}

impl std::error::Error for HubRecvError {}

/// Broadcast hub shared by every clone of one opened [`Store`]. Cheap
/// to clone; all clones publish/subscribe on the same channel.
#[derive(Clone)]
pub struct EventHub {
    tx: broadcast::Sender<Event>,
}

impl fmt::Debug for EventHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventHub")
            .field("receivers", &self.tx.receiver_count())
            .finish_non_exhaustive()
    }
}

impl EventHub {
    pub(crate) fn new() -> Self {
        Self::with_capacity(HUB_CAPACITY)
    }

    pub(crate) fn with_capacity(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(1));
        EventHub { tx }
    }

    /// Creates an independent receiver. The receiver sees only events
    /// published after this call (use `subscribe_since` to also get
    /// history backfill by seq cursor).
    pub fn subscribe(&self) -> HubReceiver {
        HubReceiver {
            rx: self.tx.subscribe(),
        }
    }

    /// Number of live receivers.
    pub fn subscriber_count(&self) -> usize {
        self.tx.receiver_count()
    }

    /// Publishes one committed event to every receiver's ring.
    /// Non-blocking; silently does nothing with zero receivers.
    pub(crate) fn publish(&self, ev: &Event) {
        let _ = self.tx.send(ev.clone());
    }
}

/// One subscriber's independent view of the hub.
pub struct HubReceiver {
    rx: broadcast::Receiver<Event>,
}

impl HubReceiver {
    /// Waits for the next published event.
    pub async fn recv(&mut self) -> Result<Event, HubRecvError> {
        use broadcast::error::RecvError;
        match self.rx.recv().await {
            Ok(ev) => Ok(ev),
            Err(RecvError::Lagged(n)) => Err(HubRecvError::Lagged(n)),
            Err(RecvError::Closed) => Err(HubRecvError::Closed),
        }
    }

    /// Non-blocking receive: `Err(Empty)` when nothing is queued.
    pub fn try_recv(&mut self) -> Result<Event, HubRecvError> {
        self.rx.try_recv().map_err(|e| match e {
            broadcast::error::TryRecvError::Empty => HubRecvError::Empty,
            broadcast::error::TryRecvError::Lagged(n) => HubRecvError::Lagged(n),
            broadcast::error::TryRecvError::Closed => HubRecvError::Closed,
        })
    }
}

impl Store {
    /// The event hub of this opened store (shared by all clones).
    pub fn hub(&self) -> EventHub {
        self.inner.hub.clone()
    }

    /// Subscribes to this store's hub: every event committed to the
    /// persistent stream from now on is delivered to the returned
    /// receiver, independent of the `TurnEvent` emit gate.
    pub fn subscribe(&self) -> HubReceiver {
        self.inner.hub.subscribe()
    }
}
