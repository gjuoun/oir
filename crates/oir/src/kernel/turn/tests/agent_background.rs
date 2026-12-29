use super::agent_support::*;
use super::*;

#[tokio::test]
async fn turn_agent_background_returns_ack_and_delivers_report() {
    let agent_args =
        serde_json::to_string(&json!({"preset": "worker", "task": "bg work"})).unwrap();
    let (mut fx, bodies, _max) = run_routed(
        "agent-bg",
        "delegate bg",
        sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args)),
        "FINAL",
        &["BG REPORT"],
        Limits::default(),
        0,
    )
    .await;
    let seen = bodies.lock().expect("bodies").clone();
    assert!(
        seen.len() >= 3,
        "parent+child+parent requests at minimum: {}",
        seen.len()
    );
    assert!(
        parent_bodies(&seen).iter().any(|b| b.contains("BG REPORT")),
        "some parent request body contains the rendered report"
    );
    let kinds = kinds(&fx.store, &fx.sid);
    let tool_result_pos = kinds.iter().position(|k| k == "tool_result").expect("ack");
    let report_pos = kinds
        .iter()
        .position(|k| k == "agent_report")
        .expect("report");
    assert!(report_pos > tool_result_pos, "report after ack: {kinds:?}");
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
    let _ = &mut fx;
}

#[tokio::test]
async fn turn_agent_background_parallel_limit_queues() {
    let args = serde_json::to_string(&json!({"preset": "worker", "task": "bg work"})).unwrap();
    let (fx, bodies, max_active) = run_routed(
        "agent-bg-par",
        "delegate two bg",
        sse_resp(&two_agent_calls_sse(&args, &args)),
        "PARENT FINAL",
        &["BG ONE", "BG TWO"],
        Limits::from_parts(1),
        60,
    )
    .await;
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(
        max_active.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "parallel limit 1 runs one child at a time across the daemon"
    );
    assert!(
        parent_bodies(&seen).iter().any(|b| b.contains("BG ONE")),
        "some parent request body contains report 1"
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
        "both reports present after end-of-turn wait: {events:?}"
    );
    assert_eq!(reports[0]["report"], "BG ONE");
    assert_eq!(reports[1]["report"], "BG TWO");
    assert_ne!(
        reports[0]["job_id"], reports[1]["job_id"],
        "call order preserved"
    );
}
