use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};

use super::{
    append_round, collect_reports, path_len, record_harness_session, stored_harness_session,
};
use crate::client::daemon::host_update::HostTurn;
use crate::client::daemon::shared::Shared;
use crate::client::daemon::test_support::TempTree;
use crate::kernel::config::CliOverrides;
use crate::kernel::peer::{PeerKind, PeerTemplate, PeerTurnOutcome};
use crate::kernel::store::{AppendOptions, SessionOptions, Store};
use crate::kernel::types::kind;

fn store_at(tag: &str) -> (TempTree, Store, String) {
    let tree = TempTree::new("oir-host-report", tag);
    let env = BTreeMap::from([
        (
            "OIR_CONFIG_DIR".to_string(),
            tree.cfg().display().to_string(),
        ),
        ("HOME".to_string(), tree.home().display().to_string()),
    ]);
    let shared = Arc::new(Shared::default());
    let cfg = shared
        .config(tree.work(), &CliOverrides::default(), &env)
        .unwrap();
    let mut store = shared.store(&cfg).unwrap();
    let sid = store
        .create_session(&cfg.cwd.to_string_lossy(), SessionOptions::default())
        .unwrap();
    (tree, store, sid)
}

#[test]
fn collect_reports_formats_peer_and_agent_reports_once() {
    let (tree, mut store, sid) = store_at("reports");
    let mut seen = path_len(&store, &sid);
    let peer = json!({
        "job_id": "j<1>",
        "status": "completed",
        "report": "<b>x</b>",
        "transcript_path": "/t",
        "usage": {"input_tokens": 1},
    });
    store
        .append(
            &sid,
            kind::PEER_REPORT,
            &peer.to_string(),
            AppendOptions::default(),
        )
        .unwrap();
    let agent = json!({
        "preset": "worker",
        "status": "completed",
        "job_id": "a1",
        "report": "done",
        "path": "/r",
        "footer": "f",
    });
    store
        .append(
            &sid,
            kind::AGENT_REPORT,
            &agent.to_string(),
            AppendOptions::default(),
        )
        .unwrap();
    let text = collect_reports(&store, &sid, &mut seen).expect("reports");
    assert!(
        text.contains(r#"<peer-result job-id="j\u003c1\u003e">"#),
        "{text}"
    );
    assert!(text.contains(r"\u003cb\u003ex\u003c/b\u003e"), "{text}");
    assert!(
        text.contains(
            "[subagent job worker \u{00b7} completed \u{00b7} job_id a1]\nreport: /r\ndone\nf"
        ),
        "{text}"
    );
    assert!(collect_reports(&store, &sid, &mut seen).is_none());
    assert_eq!(seen, path_len(&store, &sid));
    drop(tree);
}

#[test]
fn append_round_writes_user_assistant_and_tool_result_events() {
    let (tree, mut store, sid) = store_at("round");
    let mut turn = HostTurn::default();
    let _ = turn.update(
        "sid",
        &json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "hello"}}),
    );
    let _ = turn.update(
        "sid",
        &json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "call_mcp_tool", "rawInput": {"ToolName": "peer_prompt"}}),
    );
    let _ = turn.update(
        "sid",
        &json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed",
                "content": [{"type": "content", "content": {"type": "text", "text": "ack"}}]}),
    );
    let _ = turn.update(
        "sid",
        &json!({"sessionUpdate": "usage_update", "usage": {"inputTokens": 5, "outputTokens": 2}}),
    );
    let template = PeerTemplate {
        name: "agy".to_owned(),
        kind: PeerKind::Acp,
        command: vec!["agy".to_owned()],
        model: Some("gemini-helium-low".to_owned()),
        effort: None,
        mode: None,
        description: "d".to_owned(),
        env: BTreeMap::new(),
        prompt: String::new(),
    };
    let outcome = PeerTurnOutcome {
        status: "completed".to_owned(),
        report: "hello".to_owned(),
        usage: json!({"external": true, "raw": {}}),
        stop_reason: "end_turn".to_owned(),
        transcript_path: "/tmp/t.jsonl".into(),
    };
    append_round(&mut store, &sid, &template, "hi", &turn, &outcome);
    record_harness_session(&mut store, &sid, "agy", "h-1");
    assert_eq!(stored_harness_session(&store, &sid).as_deref(), Some("h-1"));
    let events = store.head_path(&sid).unwrap();
    let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            kind::USER,
            kind::ASSISTANT,
            kind::TOOL_RESULT,
            kind::HOST_SESSION
        ]
    );
    let user: Value = serde_json::from_str(&events[0].payload).unwrap();
    assert_eq!(user["text"], "hi");
    let assistant: Value = serde_json::from_str(&events[1].payload).unwrap();
    assert_eq!(assistant["model"], "gemini-helium-low");
    assert_eq!(assistant["stop_reason"], "end_turn");
    assert_eq!(assistant["content"][0]["type"], "text");
    assert_eq!(assistant["content"][1]["type"], "tool_use");
    assert_eq!(assistant["content"][1]["name"], "call_mcp_tool");
    assert_eq!(assistant["usage"]["input_tokens"], 5);
    assert_eq!(assistant["usage"]["output_tokens"], 2);
    let result: Value = serde_json::from_str(&events[2].payload).unwrap();
    assert_eq!(result["tool_use_id"], "t1");
    assert_eq!(result["content"], "ack");
    assert_eq!(result["is_error"], false);
    drop(tree);
}
