use std::sync::{Arc, Mutex};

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

/// Handle to one running child: its cancel token (kill) and steer queue.
#[derive(Debug, Clone)]
pub struct RunningChild {
    pub cancel: tokio_util::sync::CancellationToken,
    pub steer: VecSteer,
}

/// Registry of running children by child session id, shared by the
/// parent setup clones of one turn (Arc<Mutex<..>>).
pub type ChildRegistry = Arc<Mutex<std::collections::HashMap<String, RunningChild>>>;

/// A fresh empty child registry.
#[must_use]
pub fn new_child_registry() -> ChildRegistry {
    Arc::new(Mutex::new(std::collections::HashMap::new()))
}
