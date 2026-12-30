use std::sync::{Arc, Mutex};

use tokio_util::sync::CancellationToken;

/// Lease guard for one child session run (daemon seam, OIR-176): the
/// executor holds this for the child turn lifetime. Dropping it ends
/// the run (the daemon clears the session slot on drop).
pub trait SessionLease: Send {
    fn token(&self) -> CancellationToken;
    fn steer_source(&self) -> SteerQueue;
    fn push_steer(&self, text: String);
    /// Notified when new steer text arrives; the runner enables it
    /// BEFORE sampling wake state so a steer landing mid-check
    /// cannot be lost (B5). None where no notify source exists.
    fn steer_changed(&self) -> Option<Arc<tokio::sync::Notify>> {
        None
    }
    /// Atomically confirm (under the lease's own locks, in
    /// Sessions -> jobs order) that no steer is pending and the
    /// session is quiescent, so the run may be released without
    /// dropping a steer that landed after the runner's sample
    /// (B5). Default true: drop proceeds.
    fn release_if_idle(&self) -> bool {
        true
    }
}

/// Factory acquiring a SessionLease for a child session id under a
/// parent token; errors when the session is already running.
pub type SessionRunFactory =
    Arc<dyn Fn(&str, &CancellationToken) -> Result<Box<dyn SessionLease>, String> + Send + Sync>;

/// Pending steer messages drained by the turn loop at step boundaries.
#[derive(Clone, Default)]
pub struct SteerQueue {
    take: Option<Arc<dyn Fn() -> Vec<String> + Send + Sync>>,
    peek: Option<Arc<dyn Fn() -> usize + Send + Sync>>,
    changed: Option<Arc<tokio::sync::Notify>>,
}

impl SteerQueue {
    pub fn new(f: impl Fn() -> Vec<String> + Send + Sync + 'static) -> Self {
        SteerQueue {
            take: Some(Arc::new(f)),
            peek: None,
            changed: None,
        }
    }

    pub fn new_with_peek(
        f: impl Fn() -> Vec<String> + Send + Sync + 'static,
        peek: impl Fn() -> usize + Send + Sync + 'static,
    ) -> Self {
        SteerQueue {
            take: Some(Arc::new(f)),
            peek: Some(Arc::new(peek)),
            changed: None,
        }
    }

    pub fn new_with_peek_changed(
        f: impl Fn() -> Vec<String> + Send + Sync + 'static,
        peek: impl Fn() -> usize + Send + Sync + 'static,
        changed: Arc<tokio::sync::Notify>,
    ) -> Self {
        SteerQueue {
            take: Some(Arc::new(f)),
            peek: Some(Arc::new(peek)),
            changed: Some(changed),
        }
    }

    /// Notify source fired on new steer text; enable before sampling.
    pub fn changed(&self) -> Option<Arc<tokio::sync::Notify>> {
        self.changed.clone()
    }

    /// Pending count without draining; 0 when no peek is installed.
    pub fn peek_len(&self) -> usize {
        self.peek.as_ref().map_or(0, |f| f())
    }

    pub fn take(&self) -> Vec<String> {
        self.take.as_ref().map_or_else(Vec::new, |f| f())
    }
}

impl std::fmt::Debug for SteerQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SteerQueue")
    }
}

/// Queue helper shared by tests: a plain mutex-backed steer source.
#[derive(Debug, Clone, Default)]
pub struct VecSteer {
    list: Arc<Mutex<Vec<String>>>,
    changed: Arc<tokio::sync::Notify>,
}

impl VecSteer {
    pub fn push(&self, text: impl Into<String>) {
        if let Ok(mut list) = self.list.lock() {
            list.push(text.into());
        }
        self.changed.notify_waiters();
    }

    pub fn source(&self) -> SteerQueue {
        let list = self.list.clone();
        let peek_list = self.list.clone();
        SteerQueue::new_with_peek_changed(
            move || list.lock().map_or_default(|mut v| std::mem::take(&mut *v)),
            move || peek_list.lock().map_or(0, |v| v.len()),
            self.changed.clone(),
        )
    }
}
