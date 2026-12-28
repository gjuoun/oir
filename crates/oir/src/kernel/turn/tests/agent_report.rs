use super::agent_support::*;
use super::*;

#[tokio::test]
async fn subagent_report_file_written_and_payload_path() {
    let agent_args = serde_json::to_string(&json!({"preset": "worker", "task": "find x"})).unwrap();
    let responses = vec![
        sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args)),
        sse_resp(&text_sse("BG REPORT")),
        sse_resp(&text_sse("DONE")),
    ];
    let (fx, _bodies, _outcome) = run_with_responses(
        "agent-report-path",
        responses,
        "delegate",
        Limits::default(),
        Subagents::On,
    )
    .await;
    let events = fx.store.head_path(&fx.sid).unwrap();
    let report_ev = events
        .iter()
        .find(|e| e.kind == "agent_report")
        .expect("agent_report");
    let payload: serde_json::Value = serde_json::from_str(&report_ev.payload).unwrap();
    let path = payload["path"].as_str().unwrap_or_default();
    assert!(
        path.contains("/oir/agent-") && path.ends_with("-report.md"),
        "{payload}"
    );
    assert_eq!(
        std::fs::read_to_string(path).expect("report file"),
        "BG REPORT"
    );
    let _ = std::fs::remove_file(path);
}
