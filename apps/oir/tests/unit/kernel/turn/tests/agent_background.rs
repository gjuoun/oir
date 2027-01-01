use super::*;
#[tokio::test]
async fn turn_agent_background_returns_ack_and_delivers_report() {
    for (tag, prompt, name) in [
        ("agent-bg", "delegate bg", None),
        ("agent-name", "delegate bg named", Some("w1-qa")),
    ] {
        set_case(tag);
        let mut input = json!({"preset": "worker", "task": "bg work"});
        if let Some(n) = name {
            input["name"] = json!(n);
        }
        let agent_args = serde_json::to_string(&input).unwrap();
        let (mut fx, bodies, _max) = run_routed(
            tag,
            prompt,
            tc("call_a", "agent_prompt", &agent_args),
            "FINAL",
            &["BG REPORT"],
            Limits::default(),
            0,
        )
        .await;
        let seen = bodies.lock().expect("bodies").clone();
        assert!(seen.len() >= 3, "{tag}");
        let __a = parent_bodies(&seen).iter().any(|b| b.contains("BG REPORT"));
        assert!(__a, "{tag}");
        let kind_seq = kinds(&fx.store, &fx.sid);
        let tool_result_pos = kind_seq
            .iter()
            .position(|k| k == "tool_result")
            .expect("ack");
        let report_pos = kind_seq
            .iter()
            .position(|k| k == "context")
            .expect("report");
        assert!(report_pos > tool_result_pos, "{tag}");
        let spawn_pos = kind_seq
            .iter()
            .position(|k| k == "agent_spawn")
            .expect("agent_spawn");
        let __a = spawn_pos < tool_result_pos && tool_result_pos < report_pos;
        assert!(__a, "{tag}");
        let events = events_of(&fx);
        let ack: serde_json::Value = serde_json::from_str(
            &events
                .iter()
                .find(|e| e.kind == "tool_result")
                .expect("ack event")
                .payload,
        )
        .unwrap();
        assert_eq!(ack["is_error"], false, "{tag}");
        let __a0 = ack["content"].as_str().unwrap();
        has(__a0, "Started background subagent job");
        lacks(ack["content"].as_str().unwrap(), "BG REPORT");
        let report_ev = events
            .iter()
            .find(|e| e.kind == "context" && e.payload.contains("<agent-result"))
            .unwrap();
        let report = parse_json(&report_ev.payload);
        let (child_id, spawn_id) = job_id_from_spawn(&fx.store, &fx.sid);
        assert_eq!(report["job_id"], child_id, "{tag}");
        let __a = ack["content"].as_str().unwrap().matches(&child_id).count();
        assert_eq!(__a, 1, "{tag}");
        has(report["text"].as_str().unwrap(), "BG REPORT");
        if name.is_none() {
            assert!(report["text"].as_str().unwrap().contains(&format!(
                "<agent-result job-id=\"{child_id}\" outcome=\"ok\">"
            )));
        }
        assert!(
            report["text"]
                .as_str()
                .unwrap()
                .ends_with("</agent-result>"),
            "{tag}"
        );
        assert_eq!(report["outcome"], "ok", "{tag}");
        assert!(report["usage"]["input_tokens"].is_number(), "{tag}");
        assert_eq!(report["source"], "harness", "{tag}");
        lacks(report["text"].as_str().unwrap(), "report:");
        assert_eq!(report["usage"]["input_tokens"], 13, "{tag}");
        assert!(report_ev.tainted, "{tag}");
        assert_eq!(report_ev.tokens_in + report_ev.tokens_out, 0);
        let child = fx.store.get_session(&child_id).unwrap().expect("child");
        assert_eq!(child.parent_session, fx.sid, "{tag}");
        assert_eq!(child.spawn_event, Some(spawn_id), "{tag}");
        assert_eq!(child.agent, "worker", "{tag}");
        assert_eq!(kinds(&fx.store, &child_id), ["user", "assistant"], "{tag}");
        if let Some(name) = name {
            assert_eq!(child.name, name, "{tag}");
            assert_eq!(report["name"], name, "{tag}");
            assert!(
                report["text"]
                    .as_str()
                    .unwrap()
                    .contains(&format!("name=\"{name}\""))
            );
            has(report["text"].as_str().unwrap(), "BG REPORT");
        }
        let _ = &mut fx;
    }
}
#[tokio::test]
async fn turn_agent_background_parallel_limit_queues() {
    let args = json!({"preset": "worker", "task": "bg work"}).to_string();
    let __a0 = "agent-bg-par";
    let __a1 = "delegate two bg";
    let __a2 = sse_resp(&two_agent_calls_sse(&args, &args));
    let __a3 = "PARENT FINAL";
    let __a4 = &["BG ONE", "BG TWO"];
    let __a5 = Limits::from_parts(1);
    let (fx, bodies, max_active) = run_routed(__a0, __a1, __a2, __a3, __a4, __a5, 60).await;
    let seen = bodies.lock().expect("bodies").clone();
    assert_eq!(max_active.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(parent_bodies(&seen).iter().any(|b| b.contains("BG ONE")));
    let events = events_of(&fx);
    let reports: Vec<serde_json::Value> = events
        .iter()
        .filter(|e| e.kind == "context" && e.payload.contains("<agent-result"))
        .map(|e| parse_json(&e.payload))
        .collect();
    assert_eq!(reports.len(), 2);
    has(reports[0]["text"].as_str().unwrap(), "BG ONE");
    has(reports[1]["text"].as_str().unwrap(), "BG TWO");
    assert_ne!(reports[0]["job_id"], reports[1]["job_id"]);
}
#[tokio::test]
async fn turn_no_step_boundary_drain_staggered_reports_inject_next_turn() {
    let mut fx = fixture("agent-s1-drain");
    let parent_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let task_args: Vec<String> = (0..5)
        .map(|i| json!({"preset": "worker", "task": format!("stagger job{i}")}).to_string())
        .collect();
    let call_ids: Vec<String> = (0..5).map(|i| format!("call_{i}")).collect();
    let calls: Vec<(&str, &str, &str)> = (0..5)
        .map(|i| (call_ids[i].as_str(), "agent_prompt", task_args[i].as_str()))
        .collect();
    let first = sse_resp(&multi_tool_calls_sse(&calls));
    let (base, bodies, server) = start_mock_async({
        let parent_n = parent_n.clone();
        move |body: String| {
            let parent_n = parent_n.clone();
            let first = first.clone();
            Box::pin(async move {
                if body.contains("<active_agent") {
                    let idx: u64 = (0..5u64)
                        .find(|i| body.contains(&format!("stagger job{i}")))
                        .unwrap_or(0);
                    tokio::time::sleep(Duration::from_millis(idx * 150)).await;
                    tr(&format!("REPORT-job{idx}"))
                } else if parent_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    first
                } else {
                    tr("FINAL")
                }
            })
        }
    });
    let cancel = CancellationToken::new();
    let __g0 = run_default_t(&mut fx, "delegate five", base.clone(), &cancel).await;
    let outcome = __g0.expect("no hang").expect("turn ok");
    assert!((2..=6).contains(&outcome.steps));
    for _ in 0..500 {
        if !jobs::has_live_notify(&fx.sid, jobs::JobKind::Agent) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let __c1 = run_default_t(&mut fx, "continue", base.clone(), &cancel);
    let _second = __c1.await.expect("no hang").expect("second turn ok");
    server.abort();
    let seen = bodies.lock().expect("bodies").clone();
    let parents = parent_bodies(&seen);
    assert!(parents.len() >= 3);
    lacks(parents[1], "REPORT-job4");
    for i in 0..5 {
        assert!(
            parents[2..]
                .iter()
                .any(|b| b.contains(&format!("REPORT-job{i}")))
        );
    }
}
