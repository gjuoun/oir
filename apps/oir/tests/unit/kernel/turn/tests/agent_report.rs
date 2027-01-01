use super::*;
#[tokio::test]
async fn subagent_report_file_written_and_payload_path() {
    let agent_args = json!({"preset": "worker", "task": "find x"}).to_string();
    let __a0 = "agent-report-path";
    let __a1 = "delegate";
    let __a2 = vec![tc("call_a", "agent_prompt", &agent_args), tr("DONE")];
    let __t = run_routed_seq_continue(__a0, __a1, __a2, vec![tr("BG REPORT")], Limits::default());
    let (fx, _bodies, _outcome) = __t.await;
    let events = events_of(&fx);
    let report_ev = events
        .iter()
        .find(|e| e.kind == "context" && e.payload.contains("<agent-result"))
        .expect("agent-result context");
    let payload = parse_json(&report_ev.payload);
    let path = payload["path"].as_str().unwrap_or_default();
    assert!(path.contains("/oir/agent-") && path.ends_with("-report.md"));
    lacks(payload["text"].as_str().unwrap(), "report:");
    assert!(report_ev.tainted);
    assert_eq!(report_ev.tokens_in + report_ev.tokens_out, 0);
    let __h1 = std::fs::read_to_string(path).expect("report file");
    assert_eq!(__h1, "BG REPORT");
    let _ = std::fs::remove_file(path);
}
