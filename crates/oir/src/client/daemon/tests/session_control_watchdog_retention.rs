//! Watchdog wake retention (OIR-183 follow-up): only the Short config
//! is cached, but the session's last run used an uncached Long config;
//! a watchdog-woken turn must reuse that remembered Long retention
//! (the clone branch in wake_one), never the cached Short config.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::super::tests::{fixture, mock_sse, wait_idle};
use super::settle_wake_agent;
use crate::client::daemon::proto::{Line, Request};
use crate::client::daemon::session_control::handle_control;
use crate::kernel::config::CacheRetention;
use crate::kernel::store::SessionOptions;

fn retention_of(raw_body: &str) -> serde_json::Value {
    let json = raw_body.split("\r\n\r\n").nth(1).expect("request body");
    serde_json::from_str(json).expect("json body")
}

#[tokio::test]
async fn watchdog_wake_uses_last_run_long_retention() {
    let (port, bodies) = mock_sse("retention answer");
    let f = fixture("watchdog-retention", &format!("http://127.0.0.1:{port}/v1"));
    // Only the fixture's Short config stays cached. The Long config for
    // the first run is an uncached clone, so wake_one cannot find a
    // cached Long config and must clone the Short one with the
    // remembered Long retention; with the old first-match behavior
    // this test would deterministically wake with Short.
    let mut long_cfg = (*f.cfg).clone();
    long_cfg.cache_retention = CacheRetention::Long;
    let cfg_long = Arc::new(long_cfg);
    assert_eq!(f.cfg.cache_retention, CacheRetention::Short);
    assert_eq!(cfg_long.cache_retention, CacheRetention::Long);
    assert_eq!(f.cfg.db, cfg_long.db);
    assert_eq!(f.cfg.cwd, cfg_long.cwd);
    assert!(
        f.shared
            .cached_configs()
            .iter()
            .all(|c| c.cache_retention == CacheRetention::Short),
        "only Short configs cached"
    );
    let mut store = f.shared.store(&f.cfg).unwrap();
    let sid = store
        .create_session(&f.tree.work().to_string_lossy(), SessionOptions::default())
        .unwrap();
    drop(store);
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            // Last run uses the Long config (control-driven detached path).
            let line = handle_control(
                &Request::Queue {
                    session_id: sid.clone(),
                    text: "long first turn".to_owned(),
                },
                &cfg_long,
                &f.shared,
            );
            assert!(matches!(line, Line::Ack { .. }), "{line:?}");
            wait_idle(&f.shared, &sid).await;
            assert_eq!(
                f.shared.sessions.last_retention(&sid),
                Some(CacheRetention::Long)
            );
            {
                let bodies = bodies.lock().unwrap();
                assert_eq!(bodies.len(), 1, "first turn: {}", bodies.len());
                assert_eq!(
                    retention_of(&bodies[0])["prompt_cache_retention"],
                    serde_json::json!("24h")
                );
            }
            bodies.lock().unwrap().clear();
            assert!(
                f.shared
                    .cached_configs()
                    .iter()
                    .all(|c| c.cache_retention == CacheRetention::Short),
                "Long config never entered the cache"
            );
            settle_wake_agent(&sid, "agent-wake-watchdog-retention");
            tokio::task::spawn_local(crate::client::daemon::session_run::wake_watchdog(
                f.shared.clone(),
            ));
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if !f.shared.sessions.is_running(&sid) && !bodies.lock().unwrap().is_empty() {
                    break;
                }
                assert!(Instant::now() < deadline, "wake turn never finished");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
    {
        let bodies = bodies.lock().unwrap();
        assert_eq!(bodies.len(), 1, "only the woken turn: {}", bodies.len());
        assert_eq!(
            retention_of(&bodies[0])["prompt_cache_retention"],
            serde_json::json!("24h"),
            "woken turn keeps Long retention: {}",
            bodies[0]
        );
        assert!(
            bodies[0].contains("WAKE REPORT"),
            "wake turn injects report"
        );
    }
    crate::kernel::jobs::remove("agent-wake-watchdog-retention");
    drop(f.tree);
}
