use super::agent_support::*;
use super::*;

#[tokio::test]
async fn codemode_agent_background_returns_ack_and_reports_later() {
    let responses = vec![
        codemode_sse(
            "call_cm",
            "return await tools.agent_prompt({ preset: 'worker', task: 'bg work' });",
        ),
        sse_resp(&text_sse("BG REPORT")),
        sse_resp(&text_sse("FINAL")),
    ];
    let (fx, bodies, outcome) = run_with_responses(
        "cm-agent-bg",
        responses,
        "delegate bg via codemode",
        Limits::default(),
        Subagents::On,
    )
    .await;
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 3, "parent+child+parent requests");
    assert!(
        seen[2].contains("BG REPORT"),
        "next parent request carries the report: {}",
        seen[2]
    );
    assert_eq!(
        kinds(&fx.store, &fx.sid),
        [
            "user",
            "assistant",
            "tool_result",
            "agent_report",
            "assistant"
        ]
    );
    let events = fx.store.head_path(&fx.sid).unwrap();
    let ack: serde_json::Value = serde_json::from_str(&events[2].payload).unwrap();
    assert_eq!(ack["name"], "codemode", "{ack}");
    assert_eq!(ack["is_error"], false, "{ack}");
    let ack_text = ack["content"].as_str().unwrap_or_default();
    assert!(
        ack_text.contains("Started background subagent job"),
        "{ack_text}"
    );
    assert!(!ack_text.contains("BG REPORT"), "{ack_text}");
    let report_ev = events
        .iter()
        .find(|e| e.kind == "agent_report")
        .expect("agent_report");
    assert!(report_ev.tainted, "agent_report is tainted");
    let report: serde_json::Value = serde_json::from_str(&report_ev.payload).unwrap();
    assert_eq!(report["report"], "BG REPORT", "{report}");
    assert_eq!(report["preset"], "worker", "{report}");
    let children = child_sessions(&fx.store, &fx.sid);
    assert_eq!(children.len(), 1, "one child session");
    assert_eq!(
        children[0].spawn_event, "",
        "detached background child has no parent spawn event"
    );
    assert_eq!(report["job_id"], children[0].id, "{report}");
    assert!(
        events.iter().all(|e| e.kind != "agent_spawn"),
        "no parent agent_spawn event"
    );
}

#[tokio::test]
async fn codemode_agent_default_background_returns_ack_and_reports_later() {
    // No `background` input: the shared spawn parser defaults to background
    // (OIR-94), so the inner call returns the ack and the report lands later.
    let responses = vec![
        codemode_sse(
            "call_cm",
            "return await tools.agent_prompt({ preset: 'worker', task: 'default bg work' });",
        ),
        sse_resp(&text_sse("DEFAULT BG REPORT")),
        sse_resp(&text_sse("FINAL")),
    ];
    let (fx, bodies, outcome) = run_with_responses(
        "cm-agent-default-bg",
        responses,
        "delegate default bg via codemode",
        Limits::default(),
        Subagents::On,
    )
    .await;
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(seen.len(), 3, "parent+child+parent requests");
    assert!(
        seen[2].contains("DEFAULT BG REPORT"),
        "next parent request carries the report: {}",
        seen[2]
    );
    let events = fx.store.head_path(&fx.sid).unwrap();
    let ack: serde_json::Value = serde_json::from_str(&events[2].payload).unwrap();
    assert_eq!(ack["name"], "codemode", "{ack}");
    assert_eq!(ack["is_error"], false, "{ack}");
    let ack_text = ack["content"].as_str().unwrap_or_default();
    assert!(
        ack_text.contains("Started background subagent job"),
        "inner call returns the ack: {ack_text}"
    );
    assert!(!ack_text.contains("DEFAULT BG REPORT"), "{ack_text}");
    let reports: Vec<_> = events.iter().filter(|e| e.kind == "agent_report").collect();
    assert_eq!(reports.len(), 1, "report as agent_report: {events:?}");
}
