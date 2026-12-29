use std::sync::{Arc, Mutex};

use tokio_util::sync::CancellationToken;

/// Lease guard for one child session run (daemon seam, OIR-176): the
/// executor holds this for the child turn lifetime. Dropping it ends
/// the run (the daemon clears the session slot on drop).
pub trait SessionLease: Send {
    fn token(&self) -> CancellationToken;
    fn steer_source(&self) -> SteerQueue;
    fn push_steer(&self, text: String);
}

/// Factory acquiring a SessionLease for a child session id under a
/// parent token; errors when the session is already running.
pub type SessionRunFactory =
    Arc<dyn Fn(&str, &CancellationToken) -> Result<Box<dyn SessionLease>, String> + Send + Sync>;

/// Pending steer messages drained by the turn loop at step boundaries.
#[derive(Clone, Default)]
pub struct SteerQueue {
    take: Option<Arc<dyn Fn() -> Vec<String> + Send + Sync>>,
}

impl SteerQueue {
    pub fn new(f: impl Fn() -> Vec<String> + Send + Sync + 'static) -> Self {
        SteerQueue {
            take: Some(Arc::new(f)),
        }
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
pub struct VecSteer(Arc<Mutex<Vec<String>>>);

impl VecSteer {
    pub fn push(&self, text: impl Into<String>) {
        if let Ok(mut list) = self.0.lock() {
            list.push(text.into());
        }
    }

    pub fn source(&self) -> SteerQueue {
        let list = self.0.clone();
        SteerQueue::new(move || list.lock().map_or_default(|mut v| std::mem::take(&mut *v)))
    }
}
