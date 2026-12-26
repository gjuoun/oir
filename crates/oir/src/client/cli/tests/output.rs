use serde_json::{Value, json};

use super::super::turn::{
    ResultMeta, ensure_session, result_json_line, stream_event_line, turn_limits,
};
use super::cfg_for;
use crate::kernel::config::{self, CliOverrides};
use crate::kernel::cost::{self, CostBreakdown};
use crate::kernel::llm::Usage;
use crate::kernel::stats::SessionStats;
use crate::kernel::store::{SessionOptions, Store};
use crate::kernel::subagent;
use crate::kernel::turn::TurnEvent;

#[test]
fn cli_output_json_shapes() {
    let usage = Usage {
        input_tokens: 3,
        output_tokens: 2,
        ..Usage::default()
    };
    let meta = ResultMeta {
        model: "group/flash",
        model_name: "group/flash",
        cost: CostBreakdown::default(),
    };
    let mut stats = SessionStats {
        tool_calls: 4,
        tool_errors: 1,
        inner_tool_calls: 9,
        inner_tool_errors: 2,
        poll_calls: 3,
        retries: 1,
        steps: 1,
        ..SessionStats::default()
    };
    stats.stop_reasons.insert("end_turn".to_owned(), 1);
    let line = result_json_line(
        "sess-1",
        &meta,
        Some("stop"),
        false,
        None,
        "e2e-ok",
        "/tmp/oir/agent-0123abcd-report.md",
        1,
        &stats,
        &usage,
    );
    let value: Value = serde_json::from_str(&line).expect("result line is JSON");
    assert_eq!(value["type"], "result");
    assert_eq!(value["session_id"], "sess-1");
    assert_eq!(value["model"], "group/flash");
    assert_eq!(value["model_name"], "group/flash");
    assert_eq!(value["stop_reason"], "stop");
    assert_eq!(value["is_error"], false);
    assert_eq!(value["error"], Value::Null);
    assert_eq!(value["result"], "e2e-ok");
    assert_eq!(value["report_path"], "/tmp/oir/agent-0123abcd-report.md");
    assert_eq!(value["steps"], 1);
    assert_eq!(value["stats"]["tool_calls"], 4);
    assert_eq!(value["stats"]["tool_errors"], 1);
    assert_eq!(value["stats"]["inner_tool_calls"], 9);
    assert_eq!(value["stats"]["inner_tool_errors"], 2);
    assert_eq!(value["stats"]["poll_calls"], 3);
    assert_eq!(value["stats"]["retries"], 1);
    assert_eq!(value["stats"]["steps"], 1);
    assert_eq!(value["stats"]["stop_reasons"]["end_turn"], 1);
    assert_eq!(value["usage"]["input_tokens"], 3);
    assert_eq!(value["usage"]["output_tokens"], 2);
    assert_eq!(value["usage"]["cache_read_tokens"], 0);
    assert_eq!(value["usage"]["cache_write_tokens"], 0);
    assert_eq!(
        value["cost"],
        json!({"input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0, "total": 0.0})
    );

    // stream-json line sequence for a text turn: text_delta then turn_end.
    let events = [
        TurnEvent::TextDelta("e2e-ok".to_string()),
        TurnEvent::TurnEnd {
            stop_reason: Some("stop".to_string()),
            steps: 1,
            usage,
        },
    ];
    let lines: Vec<Value> = events
        .iter()
        .map(|ev| serde_json::from_str(&stream_event_line("sess-1", ev)).expect("event line JSON"))
        .collect();
    assert_eq!(lines[0]["type"], "text_delta");
    assert_eq!(lines[0]["text"], "e2e-ok");
    assert_eq!(lines[1]["type"], "turn_end");
    assert_eq!(lines[1]["steps"], 1);
    for line in &lines {
        assert_eq!(line["session_id"], "sess-1", "{line}");
    }
    let tool_line = stream_event_line(
        "sess-1",
        &TurnEvent::ToolCall {
            id: "c1".to_string(),
            name: "read".to_string(),
            input: json!({"path": "a.txt"}),
        },
    );
    let tool_value: Value = serde_json::from_str(&tool_line).expect("tool line JSON");
    assert_eq!(tool_value["type"], "tool_call");
    assert_eq!(tool_value["input"]["path"], "a.txt");
}

#[test]
fn config_bind_result_cost() {
    let usage = Usage {
        input_tokens: 500_000,
        output_tokens: 1_000_000,
        cache_read_tokens: 500_000,
        cache_write_tokens: 0,
    };
    let price = crate::kernel::catalog::Cost {
        input: 2.0,
        output: 6.0,
        cache_read: 0.25,
        cache_write: 0.0,
    };
    let meta = ResultMeta {
        model: "group/flash",
        model_name: "Flash",
        cost: cost::compute(&usage, &price),
    };
    let line = result_json_line(
        "sess-1",
        &meta,
        Some("stop"),
        false,
        None,
        "ok",
        "",
        1,
        &SessionStats::default(),
        &usage,
    );
    let value: Value = serde_json::from_str(&line).expect("result line is JSON");
    assert_eq!(value["model"], "group/flash");
    assert_eq!(value["model_name"], "Flash");
    let c = &value["cost"];
    assert!((c["input"].as_f64().unwrap() - 1.0).abs() < 1e-9, "{c}");
    assert!((c["output"].as_f64().unwrap() - 6.0).abs() < 1e-9, "{c}");
    assert!(
        (c["cacheRead"].as_f64().unwrap() - 0.125).abs() < 1e-9,
        "{c}"
    );
    assert!(
        (c["cacheWrite"].as_f64().unwrap() - 0.0).abs() < 1e-9,
        "{c}"
    );
    assert!((c["total"].as_f64().unwrap() - 7.125).abs() < 1e-9, "{c}");
}

#[test]
fn cli_turn_limits_from_config() {
    let dir = std::env::temp_dir().join(format!("oir-cli-limits-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let oir_dir = dir.join(".oir");
    std::fs::create_dir_all(&oir_dir).expect("create temp dir");
    std::fs::write(
        oir_dir.join("config.json"),
        r#"{"subagents": false, "subagent_max_parallel": 2, "subagent_max_depth": 0}"#,
    )
    .expect("write project config");
    let cfg = config::load(&dir, &CliOverrides::default()).expect("load config");
    assert_eq!(cfg.subagents, config::Subagents::Off);
    let limits = turn_limits(&cfg);
    assert_eq!(limits, subagent::Limits::from_parts(2, 0));
    assert_eq!(limits.max_parallel, 2);
    assert_eq!(limits.max_depth, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_session_new_reuses_and_continues() {
    let dir = std::env::temp_dir().join(format!("oir-cli-session-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let db = dir.join("oir.db");
    let cwd = dir.clone();
    let mut store = Store::open(&db).expect("open store");

    // Fresh run creates a session for this cwd.
    let cfg = cfg_for(db.clone(), cwd.clone(), None, false);
    let sid1 = ensure_session(&mut store, &cfg).expect("create session");
    assert_ne!(sid1, "");
    assert_eq!(
        store.get_session(&sid1).expect("get").expect("info").cwd,
        cwd.to_string_lossy()
    );

    // Pinned id reuses the existing session.
    let cfg = cfg_for(db.clone(), cwd.clone(), Some(sid1.clone()), false);
    assert_eq!(ensure_session(&mut store, &cfg).expect("reuse"), sid1);

    // Unknown pinned id errors (answers Q3), never creates.
    let cfg = cfg_for(
        db.clone(),
        cwd.clone(),
        Some("nope-unknown".to_owned()),
        false,
    );
    let err = ensure_session(&mut store, &cfg).unwrap_err();
    assert_eq!(err, "no session nope-unknown");

    // --continue picks the newest session for THIS cwd, skipping others.
    let sid2 = store
        .create_session(&cwd.to_string_lossy(), SessionOptions::default())
        .expect("second session");
    let other_cwd = dir.join("elsewhere");
    let _other = store
        .create_session(&other_cwd.to_string_lossy(), SessionOptions::default())
        .expect("other-cwd session");
    let cfg = cfg_for(db.clone(), cwd.clone(), None, true);
    assert_eq!(
        ensure_session(&mut store, &cfg).expect("continue"),
        sid2,
        "continue must pick newest same-cwd session"
    );

    // --continue with no same-cwd session creates a fresh one.
    let fresh_db = dir.join("fresh.db");
    let mut fresh = Store::open(&fresh_db).expect("open fresh store");
    let cfg = cfg_for(fresh_db, dir.join("brand-new"), None, true);
    let created = ensure_session(&mut fresh, &cfg).expect("continue creates");
    assert_ne!(created, "");
}
