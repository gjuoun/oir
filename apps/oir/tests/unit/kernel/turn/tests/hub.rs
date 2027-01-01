use super::*;
use crate::kernel::store::{Event, HubRecvError};
fn drain_rx(rx: &mut store::HubReceiver) -> Vec<Event> {
    let mut out = Vec::new();
    loop {
        match rx.try_recv() {
            Ok(ev) => out.push(ev),
            Err(HubRecvError::Empty) => return out,
            Err(e) => panic!("hub recv: {e:?}"),
        }
    }
}
fn flushed(store: &Store, rx: &mut store::HubReceiver) -> Vec<Event> {
    let mut s = store.clone();
    s.flush().expect("flush");
    drain_rx(rx)
}
#[tokio::test]
async fn hub_receives_run_events_to_every_subscriber() {
    let mut fx = fixture("hub-run");
    drop(fx.store.subscribe());
    let mut rx = fx.store.subscribe();
    let mut rx2 = fx.store.subscribe();
    let mut stream = fx.store.subscribe_since(&fx.sid, 0).expect("stream");
    let (base, _bodies, server) = text_mock("hub hello");
    let cancel = CancellationToken::new();
    let __a0 = &server;
    let __a1 = run_turn_quiet(&mut fx, "say hi", base, &params(), &cancel).await;
    ok(__a0, __a1, 1);
    let got = flushed(&fx.store, &mut rx);
    let root: Vec<&Event> = got.iter().filter(|e| e.session_id == fx.sid).collect();
    let __a = root.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>();
    assert_eq!(__a, ["user", "assistant"]);
    assert_eq!(root.iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2]);
    has(&root[1].payload, "hub hello");
    assert_eq!(flushed(&fx.store, &mut rx2), got);
    let mut seqs = Vec::new();
    while let Some(ev) = stream.try_next().expect("try_next") {
        seqs.push(ev.seq);
    }
    assert_eq!(seqs, [1, 2]);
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
    let agent_args = json!({"preset": "worker", "task": "bg work"}).to_string();
    let first = tc("call_a", "agent_prompt", &agent_args);
    let parent_n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (base, _bodies, server) = start_mock_async({
        let parent_n = parent_n.clone();
        move |body: String| {
            let parent_n = parent_n.clone();
            let first = first.clone();
            Box::pin(async move {
                if body.contains("<active_agent") {
                    tr("CHILD REPORT")
                } else if parent_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    first
                } else {
                    tr("FINAL")
                }
            })
        }
    });
    let cancel = CancellationToken::new();
    let __c1 = run_default_t(&mut fx, "delegate bg", base.clone(), &cancel);
    __c1.await.expect("no hang").expect("turn ok");
    let __a0 = &mut fx;
    let __a1 = base;
    let __a2 = &cancel;
    let __a3 = Limits::default();
    continue_after_settle(__a0, __a1, __a2, __a3, &params(), test_templates(), None).await;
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
    let __a0 = "agent_spawn";
    let spawn = pos(&|e| e.kind == "agent_spawn" && e.session_id == fx.sid, __a0);
    let __a0 = "child user";
    let child_user = pos(&|e| e.kind == "user" && e.session_id != fx.sid, __a0);
    let __a0 = "child assistant";
    let child_text = pos(&|e| e.kind == "assistant" && e.session_id != fx.sid, __a0);
    let injected = pos(
        &|e| e.kind == "context" && e.payload.contains("<agent-result"),
        "agent-result injection",
    );
    assert!(spawn < child_user && child_user < child_text);
    assert!(injected > spawn);
    let child_sid = got[child_user].session_id.clone();
    assert_eq!(got[child_text].session_id, child_sid);
    has(&got[injected].payload, "CHILD REPORT");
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
    let (base, _bodies, server) = sse_mock(vec![
        tool_call_sse("call_bg", "codemode", &args),
        text_sse("noted"),
    ]);
    let cancel = CancellationToken::new();
    let ctx = session_ctx(&fx);
    let __a0 = &mut fx;
    let __a1 = "start a background job";
    let __a2 = opts_for(&base);
    let res = run_turn_collect_t(__a0, __a1, __a2, &params(), &cancel, &ctx)
        .await
        .0;
    ok(&server, res, 2);
    let got = flushed(&fx.store, &mut rx);
    let __a = got
        .iter()
        .any(|e| e.kind == "bash_job" && e.session_id == fx.sid);
    assert!(__a);
    assert!(
        got.iter()
            .any(|e| e.kind == "context" && e.payload.contains("<bash-result"))
    );
}
