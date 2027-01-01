//! Peer-session show derivation tests (split from
//! session_control.rs for the 300-line gate).
use super::tests::{ctrl, fixture, new_child, new_session};
use crate::client::daemon::proto::{Line, Request};
use crate::kernel::store::{AppendOptions, Store};
use crate::kernel::types::kind;
fn append(store: &mut Store, sid: &str, kind: &str, payload: &str) {
    let __c1 = store.append(sid, kind, payload, AppendOptions::default());
    __c1.expect("append");
}
fn show_peer_events(f: &super::tests::Fixture, sid: &str) -> Vec<(String, String)> {
    let Line::Session { session } = ctrl(
        f,
        &Request::Show {
            session_id: sid.to_owned(),
        },
    ) else {
        panic!("show {sid} must return a session line")
    };
    session
        .peer_events
        .into_iter()
        .map(|e| (e.kind, e.text))
        .collect()
}
#[test]
fn show_peer_session_derives_clipped_peer_events() {
    let f = fixture("peer-show", "http://127.0.0.1:1/v1");
    let parent = new_session(&f);
    let peer = new_child(&f, &parent, Some("peer:agy"));
    let plain = new_session(&f);
    let msg = serde_json::json!({ "text": "x".repeat(600), "thought": "think-it" }).to_string();
    let tool =
        serde_json::json!({"title":"call_mcp_tool","status":"completed","output":"y" .repeat(250)})
            .to_string();
    {
        let mut store = f.shared.store(&f.cfg).expect("store");
        for sid in [&peer, &plain] {
            append(&mut store, sid, kind::PEER_MESSAGE, &msg);
        }
        append(&mut store, &peer, kind::PEER_TOOL, &tool);
    }
    let events = show_peer_events(&f, &peer);
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[0].0, "peer_message", "{events:?}");
    assert_eq!(events[0].1.matches('x').count(), 500, "{}", events[0].1);
    let __a = events[0].1.ends_with(" thought: think-it");
    assert!(__a, "{}", events[0].1);
    assert_eq!(events[1].0, "peer_tool", "{events:?}");
    let __a = &events[1].1;
    let __b = &format!("call_mcp_tool [completed] {}", "y".repeat(200));
    assert_eq!(__a, __b);
    assert!(show_peer_events(&f, &plain).is_empty(), "plain session");
}
#[test]
fn show_peer_session_clips_long_thought_and_pure_thought() {
    let f = fixture("peer-show-thought", "http://127.0.0.1:1/v1");
    let peer = {
        let mut store = f.shared.store(&f.cfg).expect("store");
        let work = f.tree.work().to_string_lossy().into_owned();
        let peer = store
            .create_session(
                &work,
                crate::kernel::store::SessionOptions {
                    agent: "peer:agy".to_owned(),
                    ..crate::kernel::store::SessionOptions::default()
                },
            )
            .expect("peer child");
        // (1) short body + huge thought: the thought is clipped to 500 chars.
        let long_thought =
            serde_json::json!({"text":"body","thought":"t" .repeat(4000),}).to_string();
        // (2) pure thought (empty text): shown with the thought prefix only.
        let pure_thought = serde_json::json!({ "text": "", "thought": "solo-thought" }).to_string();
        for payload in [&long_thought, &pure_thought] {
            append(&mut store, &peer, kind::PEER_MESSAGE, payload);
        }
        peer
    };
    let events = show_peer_events(&f, &peer);
    assert_eq!(events.len(), 2, "{events:?}");
    // The 4000-char thought is clipped to 500, so the whole line stays
    // bounded (body + " thought: " + 500).
    assert_eq!(events[0].1, format!("body thought: {}", "t".repeat(500)));
    assert_eq!(events[1].1, "thought: solo-thought", "{events:?}");
}
