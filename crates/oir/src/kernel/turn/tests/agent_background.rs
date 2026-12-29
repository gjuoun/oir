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
    let report_pos = kinds.iter().position(|k| k == "context").expect("report");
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
    let report_ev = events
        .iter()
        .find(|e| e.kind == "context" && e.payload.contains("<agent-result"))
        .unwrap();
    let report: serde_json::Value = serde_json::from_str(&report_ev.payload).unwrap();
    let (child_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
    assert_eq!(report["job_id"], child_id);
    assert_eq!(
        ack["content"].as_str().unwrap().matches(&child_id).count(),
        1,
        "background ack mentions the child id once: {ack}"
    );
    assert!(
        report["text"].as_str().unwrap().contains("BG REPORT"),
        "{report}"
    );
    assert!(
        report["text"].as_str().unwrap().contains(&format!(
            "<agent-result job-id=\"{child_id}\" outcome=\"ok\">"
        )),
        "{report}"
    );
    assert!(
        report["text"]
            .as_str()
            .unwrap()
            .ends_with("</agent-result>"),
        "{report}"
    );
    assert_eq!(report["outcome"], "ok");
    assert!(report["usage"]["input_tokens"].is_number(), "{report}");
    assert_eq!(report["source"], "harness");
    assert!(
        !report["text"].as_str().unwrap().contains("report:"),
        "{report}"
    );
    assert_eq!(report["usage"]["input_tokens"], 13, "{report}");
    assert!(report_ev.tainted, "agent-result appended tainted");
    assert_eq!(report_ev.tokens_in + report_ev.tokens_out, 0);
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
        .filter(|e| e.kind == "context" && e.payload.contains("<agent-result"))
        .map(|e| serde_json::from_str(&e.payload).unwrap())
        .collect();
    assert_eq!(
        reports.len(),
        2,
        "both reports present after end-of-turn wait: {events:?}"
    );
    assert!(
        reports[0]["text"].as_str().unwrap().contains("BG ONE"),
        "{reports:?}"
    );
    assert!(
        reports[1]["text"].as_str().unwrap().contains("BG TWO"),
        "{reports:?}"
    );
    assert_ne!(
        reports[0]["job_id"], reports[1]["job_id"],
        "call order preserved"
    );
}

#[tokio::test]
async fn turn_no_step_boundary_drain_staggered_reports_inject_next_turn() {
    // OIR-179: five children finish 150ms apart. With the step-
    // boundary drain gone the first parent turn ends after its
    // second request without waiting; a second turn (explicit, in
    // this runner-less kernel test) injects every settled report
    // at its first step boundary.
    let mut fx = fixture("agent-s1-drain");
    let parent_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mk_calls = |n: usize| {
        let mut chunks = Vec::new();
        for i in 0..n {
            let args = serde_json::to_string(
                &json!({"preset": "worker", "task": format!("stagger job{i}")}),
            )
            .unwrap();
            let (h, t) = args.split_at(args.len() / 2);
            chunks.push(json!({"id":"t","model":"m","choices":[{"delta":{"tool_calls":[{"index":i,"id":format!("call_{i}"),"type":"function","function":{"name":"agent_prompt","arguments":h}}]},"finish_reason":null}],"usage":null}));
            chunks.push(json!({"id":"t","model":"m","choices":[{"delta":{"tool_calls":[{"index":i,"function":{"arguments":t}}]},"finish_reason":null}],"usage":null}));
        }
        chunks.push(json!({"id":"t","model":"m","choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":null}));
        chunks.push(json!({"id":"t","model":"m","choices":[],"usage":{"prompt_tokens":11,"completion_tokens":7}}));
        sse_resp(&sse(&chunks))
    };
    let (base, bodies, server) = start_mock_async({
        let parent_n = parent_n.clone();
        let first = mk_calls(5);
        move |body: String| {
            let parent_n = parent_n.clone();
            let first = first.clone();
            Box::pin(async move {
                if body.contains("<active_agent") {
                    let idx: u64 = (0..5u64)
                        .find(|i| body.contains(&format!("stagger job{i}")))
                        .unwrap_or(0);
                    tokio::time::sleep(Duration::from_millis(idx * 150)).await;
                    sse_resp(&text_sse(&format!("REPORT-job{idx}")))
                } else if parent_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    first
                } else {
                    sse_resp(&text_sse("FINAL"))
                }
            })
        }
    });
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events_mcp(
            &mut fx.store,
            &fx.sid,
            "delegate five",
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base.clone()),
            &cancel,
            Limits::default(),
            Subagents::On,
            None,
            test_templates(),
            Arc::new(Vec::new()),
            Arc::new(Vec::new()),
            4,
            &mut |_t: &str| {},
            &mut |_e: TurnEvent| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    // S4+N3: staggered settles may add reacting steps (job0 on
    // step 3, job1 on step 4, ...); completeness is asserted on
    // the request bodies below, not the exact step count.
    assert!((2..=6).contains(&outcome.steps), "{outcome:?}");
    for _ in 0..500 {
        if !crate::kernel::jobs::has_live_notify(&fx.sid, crate::kernel::jobs::JobKind::Agent) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let _second = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events_mcp(
            &mut fx.store,
            &fx.sid,
            "continue",
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base.clone()),
            &cancel,
            Limits::default(),
            Subagents::On,
            None,
            test_templates(),
            Arc::new(Vec::new()),
            Arc::new(Vec::new()),
            4,
            &mut |_t: &str| {},
            &mut |_e: TurnEvent| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("second turn ok");
    server.abort();
    let seen = bodies.lock().expect("bodies").clone();
    let parents = parent_bodies(&seen);
    assert!(parents.len() >= 3, "parent requests: {}", parents.len());
    // N3: the 600ms job4 must not block step 2 — if a
    // step-boundary drain waited for all jobs, step 2's request
    // would already carry REPORT-job4.
    assert!(
        !parents[1].contains("REPORT-job4"),
        "step 2 must not wait for the 600ms job4"
    );
    // Reports may split across the reacting step and the second
    // turn (S4); every report must reach some later parent request.
    for i in 0..5 {
        assert!(
            parents[2..]
                .iter()
                .any(|b| b.contains(&format!("REPORT-job{i}"))),
            "later parent requests carry report {i}"
        );
    }
}

#[tokio::test]
async fn name_written_to_session_row_and_result_message() {
    let agent_args =
        serde_json::to_string(&json!({"preset": "worker", "task": "bg work", "name": "w1-qa"}))
            .unwrap();
    let (fx, _bodies, _max) = run_routed(
        "agent-name",
        "delegate bg named",
        sse_resp(&tool_call_sse("call_a", "agent_prompt", &agent_args)),
        "FINAL",
        &["BG REPORT"],
        Limits::default(),
        0,
    )
    .await;
    let (child_id, _spawn) = job_id_from_spawn(&fx.store, &fx.sid);
    let child = fx.store.get_session(&child_id).unwrap().expect("child");
    assert_eq!(child.name, "w1-qa");
    let events = fx.store.head_path(&fx.sid).unwrap();
    let report_ev = events
        .iter()
        .find(|e| e.kind == "context" && e.payload.contains("<agent-result"))
        .expect("agent-result context");
    let report: serde_json::Value = serde_json::from_str(&report_ev.payload).unwrap();
    assert_eq!(report["name"], "w1-qa", "{report}");
    assert!(
        report["text"].as_str().unwrap().contains(r#"name="w1-qa""#),
        "{report}"
    );
    assert!(
        report["text"].as_str().unwrap().contains("BG REPORT"),
        "{report}"
    );
}
