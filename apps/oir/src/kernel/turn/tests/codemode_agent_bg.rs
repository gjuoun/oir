use super::agent_support::*;
use super::*;

#[tokio::test]
async fn codemode_agent_background_returns_ack_and_reports_later() {
    let (fx, bodies, _max) = run_routed(
        "cm-agent-bg",
        "delegate bg via codemode",
        codemode_sse(
            "call_cm",
            "return await tools.agent_prompt({ preset: 'worker', task: 'bg work' });",
        ),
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
        "some parent request carries the report"
    );
    let kinds = kinds(&fx.store, &fx.sid);
    let tool_pos = kinds.iter().position(|k| k == "tool_result").expect("ack");
    let report_pos = kinds.iter().position(|k| k == "context").expect("report");
    assert!(report_pos > tool_pos, "report after ack: {kinds:?}");
    let events = fx.store.head_path(&fx.sid).unwrap();
    let ack_ev = events
        .iter()
        .find(|e| e.kind == "tool_result")
        .expect("ack event");
    let ack: serde_json::Value = serde_json::from_str(&ack_ev.payload).unwrap();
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
        .find(|e| e.kind == "context" && e.payload.contains("<agent-result"))
        .expect("agent-result context");
    assert!(report_ev.tainted, "agent-result is tainted");
    assert_eq!(report_ev.tokens_in + report_ev.tokens_out, 0);
    let report: serde_json::Value = serde_json::from_str(&report_ev.payload).unwrap();
    assert!(
        report["text"].as_str().unwrap().contains("BG REPORT"),
        "{report}"
    );
    assert_eq!(report["outcome"], "ok", "{report}");
    assert_eq!(report["source"], "harness", "{report}");
    let children = child_sessions(&fx.store, &fx.sid);
    assert_eq!(children.len(), 1, "one child session");
    assert_eq!(report["job_id"], children[0].id, "{report}");
    let spawns: Vec<_> = events.iter().filter(|e| e.kind == "agent_spawn").collect();
    assert_eq!(
        spawns.len(),
        1,
        "exactly one parent agent_spawn event: {events:?}"
    );
    assert!(
        events
            .iter()
            .position(|e| e.kind == "agent_spawn")
            .expect("spawn")
            < events
                .iter()
                .position(|e| e.kind == "tool_result")
                .expect("ack"),
        "spawn lands before the ack"
    );
    let spawn_json: serde_json::Value = serde_json::from_str(&spawns[0].payload).unwrap();
    assert_eq!(spawn_json["job_id"], children[0].id, "{spawn_json}");
    assert_eq!(spawn_json["preset"], "worker", "{spawn_json}");
    assert_eq!(
        children[0].spawn_event,
        Some(spawns[0].id),
        "detached background child links its parent spawn event"
    );
}

#[tokio::test]
async fn codemode_agent_default_background_returns_ack_and_reports_later() {
    let (fx, bodies, _max) = run_routed(
        "cm-agent-default-bg",
        "delegate default bg via codemode",
        codemode_sse(
            "call_cm",
            "return await tools.agent_prompt({ preset: 'worker', task: 'default bg work' });",
        ),
        "FINAL",
        &["DEFAULT BG REPORT"],
        Limits::default(),
        0,
    )
    .await;
    let seen = bodies.lock().expect("bodies").clone();
    assert!(
        parent_bodies(&seen)
            .iter()
            .any(|b| b.contains("DEFAULT BG REPORT")),
        "some parent request carries the report"
    );
    let events = fx.store.head_path(&fx.sid).unwrap();
    let ack_ev = events
        .iter()
        .find(|e| e.kind == "tool_result")
        .expect("ack event");
    let ack: serde_json::Value = serde_json::from_str(&ack_ev.payload).unwrap();
    assert_eq!(ack["name"], "codemode", "{ack}");
    assert_eq!(ack["is_error"], false, "{ack}");
    let ack_text = ack["content"].as_str().unwrap_or_default();
    assert!(
        ack_text.contains("Started background subagent job"),
        "inner call returns the ack: {ack_text}"
    );
    assert!(!ack_text.contains("DEFAULT BG REPORT"), "{ack_text}");
    let reports: Vec<_> = events
        .iter()
        .filter(|e| e.kind == "context" && e.payload.contains("<agent-result"))
        .collect();
    assert_eq!(
        reports.len(),
        1,
        "report as agent-result context: {events:?}"
    );
}
