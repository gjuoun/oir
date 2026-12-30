use super::agent_support::*;
use super::*;
use crate::kernel::store::{Event, HubRecvError};

fn drain_rx(rx: &mut crate::kernel::store::HubReceiver) -> Vec<Event> {
    let mut out = Vec::new();
    loop {
        match rx.try_recv() {
            Ok(ev) => out.push(ev),
            Err(HubRecvError::Empty) => return out,
            Err(e) => panic!("hub recv: {e:?}"),
        }
    }
}

/// Flushes via a clone (publish point is the flush commit) and drains.
fn flushed(store: &Store, rx: &mut crate::kernel::store::HubReceiver) -> Vec<Event> {
    let mut s = store.clone();
    s.flush().expect("flush");
    drain_rx(rx)
}

#[tokio::test]
async fn hub_receives_run_events_to_every_subscriber() {
    let mut fx = fixture("hub-run");
    // A subscriber dropped before the turn must not abort it; two live
    // subscribers (raw + since_seq) each receive the Run's events even
    // though run_turn's TurnEvent sink is a no-op (emit gate bypassed).
    drop(fx.store.subscribe());
    let mut rx = fx.store.subscribe();
    let mut rx2 = fx.store.subscribe();
    let mut stream = fx.store.subscribe_since(&fx.sid, 0).expect("stream");
    let (base, _bodies, server) = start_mock(|_n| {
        http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("hub hello"),
        )
    });
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "say hi",
            &params(),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok despite dropped subscriber");
    server.abort();
    assert_eq!(outcome.steps, 1, "{outcome:?}");
    let got = flushed(&fx.store, &mut rx);
    let root: Vec<&Event> = got.iter().filter(|e| e.session_id == fx.sid).collect();
    assert_eq!(
        root.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(),
        ["user", "assistant"]
    );
    assert_eq!(root.iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2]);
    assert!(root[1].payload.contains("hub hello"), "{}", root[1].payload);
    assert_eq!(
        flushed(&fx.store, &mut rx2),
        got,
        "second subscriber same stream"
    );
    // since_seq stream: live events, deduplicated by seq, same order.
    let mut seqs = Vec::new();
    while let Some(ev) = stream.try_next().expect("try_next") {
        seqs.push(ev.seq);
    }
    assert_eq!(seqs, [1, 2]);
    // Async next_event path on a fresh stream past the end times out.
    let mut late = fx.store.subscribe_since(&fx.sid, 2).expect("late stream");
    assert!(
        tokio::time::timeout(Duration::from_millis(50), late.next_event())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn hub_receives_detached_subagent_events() {
    let mut fx = fixture("hub-subagent");
    let mut rx = fx.store.subscribe();
    let agent_args =
        serde_json::to_string(&json!({"preset": "worker", "task": "bg work"})).unwrap();
    let first = tool_call_sse("call_a", "agent_prompt", &agent_args);
    let parent_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let child_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (base, _bodies, server) = start_mock_async({
        let parent_n = parent_n.clone();
        let child_n = child_n.clone();
        move |body: String| {
            let parent_n = parent_n.clone();
            let child_n = child_n.clone();
            let first = first.clone();
            Box::pin(async move {
                if body.contains("<active_agent") {
                    let _ = child_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    sse_resp(&text_sse("CHILD REPORT"))
                } else {
                    let n = parent_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if n == 0 {
                        sse_resp(&first)
                    } else {
                        sse_resp(&text_sse("FINAL"))
                    }
                }
            })
        }
    });
    let cancel = CancellationToken::new();
    tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events_mcp(
            &mut fx.store,
            &fx.sid,
            "delegate bg",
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
    super::runner_support::continue_after_settle(
        &mut fx,
        base,
        &cancel,
        Limits::default(),
        &params(),
        test_templates(),
        None,
    )
    .await;
    server.abort();
    let got = flushed(&fx.store, &mut rx);
    let pos = |pred: &dyn Fn(&Event) -> bool, what: &str| {
        let mut found = None;
        for (i, e) in got.iter().enumerate() {
            if pred(e) {
                found = Some(i);
                break;
            }
        }
        found.unwrap_or_else(|| panic!("hub missing {what}: {got:?}"))
    };
    let spawn = pos(
        &|e| e.kind == "agent_spawn" && e.session_id == fx.sid,
        "agent_spawn",
    );
    let child_user = pos(
        &|e| e.kind == "user" && e.session_id != fx.sid,
        "child user",
    );
    let child_text = pos(
        &|e| e.kind == "assistant" && e.session_id != fx.sid,
        "child assistant",
    );
    let injected = pos(
        &|e| e.kind == "context" && e.payload.contains("<agent-result"),
        "agent-result injection",
    );
    assert!(
        spawn < child_user && child_user < child_text,
        "spawn precedes child events"
    );
    assert!(
        injected > spawn,
        "completion injection delivered after spawn"
    );
    let child_sid = got[child_user].session_id.clone();
    assert_eq!(got[child_text].session_id, child_sid);
    assert!(
        got[injected].payload.contains("CHILD REPORT"),
        "{}",
        got[injected].payload
    );
}

#[tokio::test]
async fn hub_receives_detached_background_bash_events() {
    let mut fx = fixture("hub-bash");
    let mut rx = fx.store.subscribe();
    let code = concat!(
        "const h = await tools.bash({command: \"printf bg-notify; sleep 0.1\", background: true}); ",
        "await tools.bash({command: \"sleep 0.5\"}); return h;"
    );
    let args = json!({ "code": code }).to_string();
    let first = tool_call_sse("call_bg", "codemode", &args);
    let (base, _bodies, server) = start_mock(move |n| {
        if n == 1 {
            http_response("200 OK", "content-type: text/event-stream\r\n", &first)
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("noted"),
            )
        }
    });
    let cancel = CancellationToken::new();
    let mut ctx = tool_ctx(&fx.dir);
    ctx.session = Some(fx.sid.clone());
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "start a background job",
            &params(),
            &ctx,
            &opts_for(base),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let got = flushed(&fx.store, &mut rx);
    assert!(
        got.iter()
            .any(|e| e.kind == "bash_job" && e.session_id == fx.sid),
        "hub received detached bash_job: {got:?}"
    );
    assert!(
        got.iter()
            .any(|e| e.kind == "context" && e.payload.contains("<bash-result")),
        "hub received bash completion context: {got:?}"
    );
}
