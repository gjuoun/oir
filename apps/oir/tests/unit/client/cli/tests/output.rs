use super::super::turn::{ResultMeta, result_json_line, stream_event_line, turn_limits};
use crate::kernel::config::{self, CliOverrides};
use crate::kernel::cost::{self, CostBreakdown};
use crate::kernel::llm::Usage;
use crate::kernel::stats::SessionStats;
use crate::kernel::subagent;
use crate::kernel::turn::TurnEvent;
use serde_json::{Value, json};
fn result_value(
    meta: &ResultMeta,
    usage: &Usage,
    stats: &SessionStats,
    result: &str,
    report: &str,
) -> Value {
    let __a0 = "sess-1";
    let __a1 = Some("stop");
    let __a2 = result;
    let line = result_json_line(__a0, meta, __a1, false, None, __a2, report, 1, stats, usage);
    serde_json::from_str(&line).expect("result line is JSON")
}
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
    let __a0 = "/tmp/oir/agent-0123abcd-report.md";
    let value = result_value(&meta, &usage, &stats, "e2e-ok", __a0);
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
    let value = result_value(&meta, &usage, &SessionStats::default(), "ok", "");
    assert_eq!(value["model"], "group/flash");
    assert_eq!(value["model_name"], "Flash");
    let c = &value["cost"];
    assert!((c["input"].as_f64().unwrap() - 1.0).abs() < 1e-9, "{c}");
    assert!((c["output"].as_f64().unwrap() - 6.0).abs() < 1e-9, "{c}");
    let __a = (c["cacheRead"].as_f64().unwrap() - 0.125).abs() < 1e-9;
    assert!(__a, "{c}");
    let __a = (c["cacheWrite"].as_f64().unwrap() - 0.0).abs() < 1e-9;
    assert!(__a, "{c}");
    assert!((c["total"].as_f64().unwrap() - 7.125).abs() < 1e-9, "{c}");
}
#[test]
fn cli_turn_limits_from_config() {
    let dir = super::temp_dir("limits");
    let oir_dir = dir.join(".oir");
    std::fs::create_dir_all(&oir_dir).expect("create temp dir");
    let __a0 = r#"{"subagents": true, "subagent_max_parallel": 2}"#;
    std::fs::write(oir_dir.join("config.json"), __a0).expect("write project config");
    // Explicit temp HOME: never resolve config from the real env (OIR-191 rework).
    let cfg = config::load_with(&dir, &CliOverrides::default(), &super::env_for(&dir))
        .expect("load config");
    assert_eq!(cfg.subagents, config::Subagents::On);
    let limits = turn_limits(&cfg);
    assert_eq!(limits, subagent::Limits::from_parts(2));
    assert_eq!(limits.max_parallel, 2);
    let _ = std::fs::remove_dir_all(&dir);
}
