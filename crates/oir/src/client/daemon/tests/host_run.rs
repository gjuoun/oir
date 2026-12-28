use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use super::{ensure_host_session, run_host_turns};
use crate::client::daemon::host_report::stored_harness_session;
use crate::client::daemon::proto::Line;
use crate::client::daemon::shared::Shared;
use crate::client::daemon::test_support::TempTree;
use crate::kernel::config::{CliOverrides, Config};
use crate::kernel::types::kind;

struct Fixture {
    tree: TempTree,
    shared: Arc<Shared>,
    cfg: Arc<Config>,
    record: PathBuf,
}

fn fixture(tag: &str, mode: &str, delay_ms: &str) -> Fixture {
    let tree = TempTree::new("oir-host-run", tag);
    let record = tree.cfg().join("record.jsonl");
    let peers = tree.cfg().join("peers");
    std::fs::create_dir_all(&peers).unwrap();
    let fake = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/kernel/peer/tests/fake_acp.mjs"
    );
    let tpl = format!(
        "---\ntype: acp\ncommand: [\"bun\", \"run\", \"{fake}\"]\nenv: {{FAKE_ACP_RECORD: \"{}\", FAKE_ACP_MODE: \"{mode}\", FAKE_ACP_DELAY_MS: \"{delay_ms}\"}}\ndescription: fake host harness\n---\n",
        record.display()
    );
    std::fs::write(peers.join("fake.md"), tpl).unwrap();
    let env = BTreeMap::from([
        (
            "OIR_CONFIG_DIR".to_string(),
            tree.cfg().display().to_string(),
        ),
        ("HOME".to_string(), tree.home().display().to_string()),
    ]);
    let shared = Arc::new(Shared::default());
    shared.set_http_mcp_addr("127.0.0.1:9".parse().unwrap());
    let cfg = shared
        .config(tree.work(), &CliOverrides::default(), &env)
        .unwrap();
    Fixture {
        tree,
        shared,
        cfg,
        record,
    }
}

fn frames(record: &Path) -> Vec<Value> {
    std::fs::read_to_string(record)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn prompt_texts(frame: &Value) -> Vec<String> {
    frame["params"]["prompt"]
        .as_array()
        .map_or_default(|items| {
            items
                .iter()
                .filter_map(|p| p["text"].as_str().map(str::to_owned))
                .collect()
        })
}

#[tokio::test]
async fn host_loop_streams_updates_injects_prompt_and_persists() {
    let f = fixture("loop", "tool_calls", "0");
    let mut store = f.shared.store(&f.cfg).unwrap();
    let sid = ensure_host_session(&mut store, &f.cfg, Some("fake")).unwrap();
    let template = f.cfg.peer_templates[0].clone();
    let lease = f.shared.sessions.begin_run(&sid).unwrap();
    f.shared.sessions.queue(&sid, "second".to_owned());
    let mut lines: Vec<Line> = Vec::new();
    run_host_turns(
        &f.cfg,
        &f.shared,
        &sid,
        lease,
        template,
        Some("hello".to_owned()),
        &mut store,
        &mut |line| lines.push(line),
    )
    .await;
    assert!(
        lines
            .iter()
            .any(|l| matches!(l, Line::TextDelta { text, .. } if text == "FAKE-REPORT:"))
    );
    assert!(
        lines
            .iter()
            .any(|l| matches!(l, Line::ToolCall { name, .. } if name == "call_mcp_tool"))
    );
    assert!(
        lines
            .iter()
            .any(|l| matches!(l, Line::ToolResult { content, .. } if content == "ACK-1"))
    );
    let result = lines
        .iter()
        .find_map(|l| match l {
            Line::Result {
                result,
                is_error,
                stop_reason,
                ..
            } => Some((result.clone(), *is_error, stop_reason.clone())),
            _ => None,
        })
        .expect("result line");
    assert!(
        result.0.starts_with("FAKE-REPORT:You are oir"),
        "{}",
        result.0
    );
    assert!(result.0.ends_with("hello"), "{}", result.0);
    assert!(!result.1);
    assert_eq!(result.2.as_deref(), Some("end_turn"));

    let frames = frames(&f.record);
    let new = frames
        .iter()
        .find(|f| f["method"] == "session/new")
        .expect("session/new");
    let mcp = &new["params"]["mcpServers"][0];
    assert_eq!(mcp["type"], "http");
    assert_eq!(mcp["name"], "oir");
    assert_eq!(mcp["url"], "http://127.0.0.1:9/mcp");
    assert_eq!(mcp["headers"][0]["name"], "Authorization");
    let auth = mcp["headers"][0]["value"].as_str().expect("auth value");
    assert!(
        auth.strip_prefix("Bearer ")
            .is_some_and(|token| token.len() == 64),
        "{auth}"
    );
    let prompts: Vec<Vec<String>> = frames
        .iter()
        .filter(|f| f["method"] == "session/prompt")
        .map(prompt_texts)
        .collect();
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    assert!(prompts[0][0].contains("<oir-mcp>"), "{}", prompts[0][0]);
    assert!(prompts[0][0].ends_with("\n\nhello"), "{}", prompts[0][0]);
    assert_eq!(prompts[1], vec!["second".to_owned()]);

    assert_eq!(
        stored_harness_session(&store, &sid).as_deref(),
        Some("fake-acp-1")
    );
    let events = store.head_path(&sid).unwrap();
    let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            kind::HOST_SESSION,
            kind::USER,
            kind::ASSISTANT,
            kind::TOOL_RESULT,
            kind::USER,
            kind::ASSISTANT,
            kind::TOOL_RESULT
        ]
    );
    let assistant: Value = serde_json::from_str(&events[2].payload).unwrap();
    assert_eq!(assistant["stop_reason"], "end_turn");
    assert!(
        assistant["content"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["type"] == "tool_use" && b["name"] == "call_mcp_tool")
    );
    // usage_update (11) plus the prompt response usage (11) both count.
    assert_eq!(assistant["usage"]["input_tokens"], 22);
    drop(f.tree);
}

#[tokio::test]
async fn host_loop_resumes_harness_session_without_reprefixing() {
    let f = fixture("resume", "set_model", "0");
    let mut store = f.shared.store(&f.cfg).unwrap();
    let sid = ensure_host_session(&mut store, &f.cfg, Some("fake")).unwrap();
    let template = f.cfg.peer_templates[0].clone();
    for text in ["first", "again"] {
        let lease = f.shared.sessions.begin_run(&sid).unwrap();
        let mut lines: Vec<Line> = Vec::new();
        run_host_turns(
            &f.cfg,
            &f.shared,
            &sid,
            lease,
            template.clone(),
            Some(text.to_owned()),
            &mut store,
            &mut |line| lines.push(line),
        )
        .await;
        assert!(lines.iter().any(|l| matches!(
            l,
            Line::Result {
                is_error: false,
                ..
            }
        )));
    }
    let frames = frames(&f.record);
    assert_eq!(
        frames
            .iter()
            .filter(|f| f["method"] == "session/new")
            .count(),
        1
    );
    let load = frames
        .iter()
        .find(|f| f["method"] == "session/load")
        .expect("session/load");
    assert_eq!(load["params"]["sessionId"], "fake-acp-1");
    assert_eq!(load["params"]["mcpServers"][0]["name"], "oir");
    assert_eq!(load["params"]["mcpServers"][0]["type"], "http");
    let prompts: Vec<Vec<String>> = frames
        .iter()
        .filter(|f| f["method"] == "session/prompt")
        .map(prompt_texts)
        .collect();
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    assert!(prompts[0][0].contains("<oir-mcp>"));
    assert_eq!(prompts[1], vec!["again".to_owned()]);
    drop(f.tree);
}

#[tokio::test]
async fn host_loop_cancel_stops_with_cancelled_result() {
    let f = fixture("cancel", "ignore_cancel", "400");
    let mut store = f.shared.store(&f.cfg).unwrap();
    let sid = ensure_host_session(&mut store, &f.cfg, Some("fake")).unwrap();
    let template = f.cfg.peer_templates[0].clone();
    let lease = f.shared.sessions.begin_run(&sid).unwrap();
    let token = lease.token.clone();
    let mut lines: Vec<Line> = Vec::new();
    let mut emit = |line: Line| {
        if matches!(line, Line::TextDelta { .. }) {
            token.cancel();
        }
        lines.push(line);
    };
    run_host_turns(
        &f.cfg,
        &f.shared,
        &sid,
        lease,
        template,
        Some("hello".to_owned()),
        &mut store,
        &mut emit,
    )
    .await;
    let result = lines
        .iter()
        .find_map(|l| match l {
            Line::Result {
                is_error,
                stop_reason,
                ..
            } => Some((*is_error, stop_reason.clone())),
            _ => None,
        })
        .expect("result line");
    assert!(!result.0);
    assert_eq!(result.1.as_deref(), Some("cancelled"));
    drop(f.tree);
}
