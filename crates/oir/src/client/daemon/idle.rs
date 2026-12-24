//! Idle debounce for the daemon: stay alive while any session runs, then
//! keep an idle timer that restarts whenever a new session arrives.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use tokio::sync::Notify;

/// Default idle window after the last session ends (1 hour).
pub const DEFAULT_IDLE_MS: u64 = 3_600_000;

/// Environment variable overriding the idle window (milliseconds).
pub const IDLE_ENV: &str = "OIR_DAEMON_IDLE_MS";

/// Tracks active sessions and a generation bumped on every session start.
pub struct IdleTracker {
    active: AtomicUsize,
    generation: AtomicU64,
    notify: Notify,
}

impl IdleTracker {
    pub fn new() -> Self {
        IdleTracker {
            active: AtomicUsize::new(0),
            generation: AtomicU64::new(0),
            notify: Notify::new(),
        }
    }

    pub fn active(&self) -> usize {
        self.active.load(Ordering::SeqCst)
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// Registers a running session; the returned guard releases it on drop.
    pub fn enter(self: &Arc<Self>) -> IdleGuard {
        self.active.fetch_add(1, Ordering::SeqCst);
        self.bump();
        IdleGuard {
            tracker: self.clone(),
        }
    }

    fn bump(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.notify.notify_one();
    }
}

impl Default for IdleTracker {
    fn default() -> Self {
        Self::new()
    }
}

/// Keeps one session counted as active until dropped.
pub struct IdleGuard {
    tracker: Arc<IdleTracker>,
}

impl Drop for IdleGuard {
    fn drop(&mut self) {
        self.tracker.active.fetch_sub(1, Ordering::SeqCst);
        self.tracker.bump();
    }
}

/// Resolves when the daemon has been idle for the idle window after the
/// last session ended. New sessions during the window restart the timer.
pub async fn wait_idle(tracker: &IdleTracker, idle: Duration) {
    loop {
        while tracker.active() > 0 {
            tracker.notify.notified().await;
        }
        let generation = tracker.generation();
        tokio::select! {
            () = tokio::time::sleep(idle) => {
                if tracker.active() == 0 && tracker.generation() == generation {
                    return;
                }
            }
            () = tracker.notify.notified() => {}
        }
    }
}

/// Parses the idle window from an env map; invalid values fall back to
/// the default and return a warning line.
pub fn idle_ms_from_map(env: &BTreeMap<String, String>) -> (u64, Option<String>) {
    let raw = env.get(IDLE_ENV).map(String::as_str);
    parse_idle_ms(raw)
}

/// Parses an optional raw value for IDLE_ENV.
pub fn parse_idle_ms(raw: Option<&str>) -> (u64, Option<String>) {
    let Some(value) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return (DEFAULT_IDLE_MS, None);
    };
    match value.parse::<u64>() {
        Ok(ms) => (ms, None),
        Err(_) => (
            DEFAULT_IDLE_MS,
            Some(format!(
                "{IDLE_ENV} invalid value {value:?}; using default {DEFAULT_IDLE_MS}ms"
            )),
        ),
    }
}

#[cfg(test)]
#[path = "tests/idle.rs"]
mod tests;
