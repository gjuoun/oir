//! Peer-session show derivation tests (split from
//! session_control.rs for the 300-line gate).

use super::tests::fixture;
use crate::client::daemon::proto::{Line, Request};
use crate::client::daemon::session_control::handle_control;
use crate::kernel::store::SessionOptions;
use crate::kernel::types::kind;

#[test]
fn show_peer_session_derives_clipped_peer_events() {
    let f = fixture("peer-show", "http://127.0.0.1:1/v1");
    let mut store = f.shared.store(&f.cfg).expect("store");
    let work = f.tree.work().to_string_lossy().into_owned();
    let parent = store
        .create_session(&work, SessionOptions::default())
        .expect("parent");
    let peer = store
        .create_session(
            &work,
            SessionOptions {
                parent_session: parent.clone(),
                agent: "peer:agy".to_owned(),
                ..SessionOptions::default()
            },
        )
        .expect("peer child");
    let plain = store
        .create_session(&work, SessionOptions::default())
        .expect("plain");
    let msg = serde_json::json!({ "text": "x".repeat(600), "thought": "think-it" }).to_string();
    let tool = serde_json::json!({
        "title": "call_mcp_tool", "status": "completed", "output": "y".repeat(250)
    })
    .to_string();
    for sid in [&peer, &plain] {
        store
            .append(
                sid,
                kind::PEER_MESSAGE,
                &msg,
                crate::kernel::store::AppendOptions::default(),
            )
            .expect("append msg");
    }
    store
        .append(
            &peer,
            kind::PEER_TOOL,
            &tool,
            crate::kernel::store::AppendOptions::default(),
        )
        .expect("append tool");
    drop(store);
    let line = handle_control(
        &Request::Show {
            session_id: peer.clone(),
        },
        &f.cfg,
        &f.shared,
    );
    let Line::Session { session } = line else {
        panic!("show peer: {line:?}")
    };
    assert_eq!(session.peer_events.len(), 2, "{session:?}");
    assert_eq!(session.peer_events[0].kind, "peer_message");
    assert_eq!(session.peer_events[0].text.matches('x').count(), 500);
    assert!(
        session.peer_events[0].text.ends_with(" thought: think-it"),
        "{}",
        session.peer_events[0].text
    );
    assert_eq!(session.peer_events[1].kind, "peer_tool");
    assert_eq!(
        session.peer_events[1].text,
        format!("call_mcp_tool [completed] {}", "y".repeat(200))
    );
    let line = handle_control(
        &Request::Show {
            session_id: plain.clone(),
        },
        &f.cfg,
        &f.shared,
    );
    let Line::Session { session } = line else {
        panic!("show plain: {line:?}")
    };
    assert!(session.peer_events.is_empty(), "{session:?}");
}

#[test]
fn show_peer_session_clips_long_thought_and_pure_thought() {
    let f = fixture("peer-show-thought", "http://127.0.0.1:1/v1");
    let mut store = f.shared.store(&f.cfg).expect("store");
    let work = f.tree.work().to_string_lossy().into_owned();
    let peer = store
        .create_session(
            &work,
            SessionOptions {
                agent: "peer:agy".to_owned(),
                ..SessionOptions::default()
            },
        )
        .expect("peer child");
    // (1) short body + huge thought: the thought is clipped to 500 chars.
    let long_thought = serde_json::json!({
        "text": "body",
        "thought": "t".repeat(4000),
    })
    .to_string();
    // (2) pure thought (empty text): shown with the thought prefix only.
    let pure_thought = serde_json::json!({ "text": "", "thought": "solo-thought" }).to_string();
    for payload in [&long_thought, &pure_thought] {
        store
            .append(
                &peer,
                kind::PEER_MESSAGE,
                payload,
                crate::kernel::store::AppendOptions::default(),
            )
            .expect("append msg");
    }
    drop(store);
    let line = handle_control(
        &Request::Show {
            session_id: peer.clone(),
        },
        &f.cfg,
        &f.shared,
    );
    let Line::Session { session } = line else {
        panic!("show peer: {line:?}")
    };
    assert_eq!(session.peer_events.len(), 2, "{session:?}");
    // The 4000-char thought is clipped to 500, so the whole line stays
    // bounded (body + " thought: " + 500).
    assert_eq!(
        session.peer_events[0].text,
        format!("body thought: {}", "t".repeat(500))
    );
    assert_eq!(
        session.peer_events[1].text, "thought: solo-thought",
        "{session:?}"
    );
}
