use super::agent_support::*;
use super::*;

#[tokio::test]
async fn turn_agent_background_returns_ack_and_delivers_report() {
    let agent_args =
        serde_json::to_string(&json!({"preset": "worker", "task": "bg work"})).unwrap();
    let responses = vec![
        sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args)),
        sse_resp(&text_sse("BG REPORT")),
        sse_resp(&text_sse("FINAL")),
    ];
    let (fx, bodies, _outcome) = run_with_responses(
        "agent-bg",
        responses,
        "delegate bg",
        Limits::default(),
        Subagents::On,
    )
    .await;
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 3, "parent+child+parent requests: {seen:?}");
    assert!(
        seen[2].contains("BG REPORT"),
        "next parent request body contains rendered report: {}",
        seen[2]
    );
    assert_eq!(
        kinds(&fx.store, &fx.sid),
        [
            "user",
            "assistant",
            "agent_spawn",
            "tool_result",
            "agent_report",
            "assistant"
        ]
    );
    let events = fx.store.head_path(&fx.sid).unwrap();
    let ack: serde_json::Value = serde_json::from_str(&events[3].payload).unwrap();
    assert_eq!(ack["is_error"], false, "{ack}");
    assert!(
        ack["content"]
            .as_str()
            .unwrap()
            .contains("Started background subagent job"),
        "{ack}"
    );
    assert!(
        !ack["content"].as_str().unwrap().contains("BG REPORT"),
        "{ack}"
    );
    let report_ev = events.iter().find(|e| e.kind == "agent_report").unwrap();
    let report: serde_json::Value = serde_json::from_str(&report_ev.payload).unwrap();
    let (child_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
    assert_eq!(report["job_id"], child_id);
    assert_eq!(
        ack["content"].as_str().unwrap().matches(&child_id).count(),
        1,
        "background ack mentions the child id once: {ack}"
    );
    assert_eq!(report["report"], "BG REPORT");
    assert_eq!(report["preset"], "worker");
    assert!(!report["status"].as_str().unwrap().is_empty(), "{report}");
    assert_eq!(report["usage"]["input_tokens"], 13, "{report}");
    assert!(report_ev.tainted, "agent_report appended tainted");
}

#[tokio::test]
async fn turn_agent_background_parallel_limit_queues() {
    let args = serde_json::to_string(&json!({"preset": "worker", "task": "bg work"})).unwrap();
    let responses = vec![
        sse_resp(&two_agent_calls_sse(&args, &args)),
        sse_resp(&text_sse("BG ONE")),
        sse_resp(&text_sse("PARENT FINAL")),
        sse_resp(&text_sse("BG TWO")),
    ];
    let (fx, bodies, _outcome) = run_with_responses(
        "agent-bg-par",
        responses,
        "delegate two bg",
        Limits::from_parts(1, 1),
        Subagents::On,
    )
    .await;
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 4, "parent+child1+parent+child2 requests");
    assert!(
        seen[2].contains("BG ONE"),
        "first boundary delivered report 1: {}",
        seen[2]
    );
    assert!(
        !seen[2].contains("BG TWO"),
        "parallel limit 1 queues the second child past the first boundary: {}",
        seen[2]
    );
    let events = fx.store.head_path(&fx.sid).unwrap();
    let reports: Vec<serde_json::Value> = events
        .iter()
        .filter(|e| e.kind == "agent_report")
        .map(|e| serde_json::from_str(&e.payload).unwrap())
        .collect();
    assert_eq!(
        reports.len(),
        2,
        "both reports present after end-of-turn drain: {events:?}"
    );
    assert_eq!(reports[0]["report"], "BG ONE");
    assert_eq!(reports[1]["report"], "BG TWO");
    assert_ne!(
        reports[0]["job_id"], reports[1]["job_id"],
        "call order preserved"
    );
}
