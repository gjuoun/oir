use super::*;
#[tokio::test]
async fn codemode_agent_background_returns_ack_and_reports_later() {
    for (tag, prompt, task, report) in [
        (
            "cm-agent-bg",
            "delegate bg via codemode",
            "bg work",
            "BG REPORT",
        ),
        (
            "cm-agent-default-bg",
            "delegate default bg via codemode",
            "default bg work",
            "DEFAULT BG REPORT",
        ),
    ] {
        set_case(tag);
        let script =
            format!("return await tools.agent_prompt({{ preset: 'worker', task: '{task}' }});");
        let __a0 = tag;
        let __a1 = prompt;
        let __a2 = codemode_sse("call_cm", &script);
        let __a3 = "FINAL";
        let __a4 = &[report];
        let __a5 = Limits::default();
        let (fx, bodies, _max) = run_routed(__a0, __a1, __a2, __a3, __a4, __a5, 0).await;
        let seen = bodies.lock().expect("bodies").clone();
        assert!(seen.len() >= 3, "{tag}");
        let __a = parent_bodies(&seen).iter().any(|b| b.contains(report));
        assert!(__a, "{tag}");
        let kinds = kinds(&fx.store, &fx.sid);
        let tool_pos = kinds.iter().position(|k| k == "tool_result").expect("ack");
        let report_pos = kinds.iter().position(|k| k == "context").expect("report");
        assert!(report_pos > tool_pos, "{tag}");
        let events = events_of(&fx);
        let ack_ev = events
            .iter()
            .find(|e| e.kind == "tool_result")
            .expect("ack event");
        let ack = parse_json(&ack_ev.payload);
        assert_eq!(ack["name"], "codemode", "{tag}");
        assert_eq!(ack["is_error"], false, "{tag}");
        let ack_text = ack["content"].as_str().unwrap_or_default();
        has(ack_text, "Started background subagent job");
        assert!(!ack_text.contains(report));
        let report_ev = events
            .iter()
            .find(|e| e.kind == "context" && e.payload.contains("<agent-result"))
            .expect("agent-result context");
        assert!(report_ev.tainted, "{tag}");
        assert_eq!(report_ev.tokens_in + report_ev.tokens_out, 0);
        let reports: Vec<_> = events
            .iter()
            .filter(|e| e.kind == "context" && e.payload.contains("<agent-result"))
            .collect();
        assert_eq!(reports.len(), 1, "{tag}");
        let report_json = parse_json(&report_ev.payload);
        assert!(report_json["text"].as_str().unwrap().contains(report));
        assert_eq!(report_json["outcome"], "ok", "{tag}");
        assert_eq!(report_json["source"], "harness", "{tag}");
        let children = child_sessions(&fx.store, &fx.sid);
        assert_eq!(children.len(), 1, "{tag}");
        assert_eq!(children[0].spawn_event, None, "{tag}");
        assert_eq!(report_json["job_id"], children[0].id, "{tag}");
        assert!(events.iter().all(|e| e.kind != "agent_spawn"), "{tag}");
    }
}
