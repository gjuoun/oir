use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use super::{DEFAULT_IDLE_MS, IDLE_ENV, IdleTracker, idle_ms_from_map, parse_idle_ms, wait_idle};

fn spawn_wait(tracker: &Arc<IdleTracker>, ms: u64) -> tokio::task::JoinHandle<()> {
    let t = tracker.clone();
    tokio::spawn(async move {
        wait_idle(&t, Duration::from_millis(ms)).await;
    })
}

async fn settle() {
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn idle_never_expires_while_active() {
    let tracker = Arc::new(IdleTracker::new());
    let guard = tracker.enter();
    let task = spawn_wait(&tracker, 1000);
    settle().await;
    tokio::time::advance(Duration::from_millis(10_000)).await;
    settle().await;
    assert!(!task.is_finished(), "active session must keep daemon alive");
    drop(guard);
    settle().await;
    tokio::time::advance(Duration::from_millis(1000)).await;
    settle().await;
    assert!(task.is_finished(), "idle expiry after last session ends");
}

#[tokio::test(start_paused = true)]
async fn idle_expires_exactly_after_window() {
    let tracker = Arc::new(IdleTracker::new());
    let task = spawn_wait(&tracker, 1000);
    settle().await;
    tokio::time::advance(Duration::from_millis(999)).await;
    settle().await;
    assert!(!task.is_finished(), "must not expire before idle window");
    tokio::time::advance(Duration::from_millis(1)).await;
    settle().await;
    assert!(task.is_finished(), "must expire at idle window");
}

#[tokio::test(start_paused = true)]
async fn new_session_resets_idle_timer() {
    let tracker = Arc::new(IdleTracker::new());
    let task = spawn_wait(&tracker, 1000);
    settle().await;
    tokio::time::advance(Duration::from_millis(500)).await;
    let guard = tracker.enter();
    settle().await;
    tokio::time::advance(Duration::from_millis(100)).await;
    drop(guard);
    settle().await;
    tokio::time::advance(Duration::from_millis(900)).await;
    settle().await;
    assert!(!task.is_finished(), "new session must restart idle timer");
    tokio::time::advance(Duration::from_millis(100)).await;
    settle().await;
    assert!(
        task.is_finished(),
        "restarted timer expires after full window"
    );
}

#[test]
fn idle_env_default_value() {
    let (ms, warning) = parse_idle_ms(None);
    assert_eq!(ms, DEFAULT_IDLE_MS);
    assert_eq!(ms, 3_600_000);
    assert!(warning.is_none());
    let empty = BTreeMap::new();
    assert_eq!(idle_ms_from_map(&empty).0, DEFAULT_IDLE_MS);
}

#[test]
fn idle_env_override_and_invalid_fallback() {
    let mut env = BTreeMap::new();
    env.insert(IDLE_ENV.to_owned(), "250".to_owned());
    assert_eq!(idle_ms_from_map(&env), (250, None));
    env.insert(IDLE_ENV.to_owned(), "not-a-number".to_owned());
    let (ms, warning) = idle_ms_from_map(&env);
    assert_eq!(ms, DEFAULT_IDLE_MS);
    let warning = warning.expect("invalid value must warn");
    assert!(warning.contains(IDLE_ENV), "{warning}");
    assert!(warning.contains("not-a-number"), "{warning}");
    env.insert(IDLE_ENV.to_owned(), "   ".to_owned());
    assert_eq!(idle_ms_from_map(&env), (DEFAULT_IDLE_MS, None));
}
