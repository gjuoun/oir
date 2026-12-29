use super::agent_support::*;
use super::*;
use crate::kernel::turn::turn_subagent::prepare_agent_call;
use crate::kernel::turn::{SessionLease, VecSteer};
use std::sync::Mutex as StdMutex;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

struct FakeLease {
    token: CancellationToken,
    steer: VecSteer,
}

impl SessionLease for FakeLease {
    fn token(&self) -> CancellationToken {
        self.token.clone()
    }

    fn steer_source(&self) -> SteerQueue {
        self.steer.source()
    }

    fn push_steer(&self, text: String) {
        self.steer.push(text);
    }
}

#[tokio::test]
async fn agent_executor_holds_lease_and_stop_token_cancels_child() {
    let mut fx = fixture("agent-executor-lease");
    let (base, bodies, server) = start_mock_async(|_body: String| {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(120)).await;
            sse_resp(&text_sse("CHILD TEXT"))
        })
    });
    let fake_steer = VecSteer::default();
    let acquired: Arc<StdMutex<Vec<(String, CancellationToken)>>> =
        Arc::new(StdMutex::new(Vec::new()));
    let factory_steer = fake_steer.clone();
    let factory_acquired = acquired.clone();
    let factory: SessionRunFactory = Arc::new(move |sid: &str, parent: &CancellationToken| {
        let token = parent.child_token();
        factory_acquired
            .lock()
            .expect("acquired")
            .push((sid.to_owned(), token.clone()));
        Ok(Box::new(FakeLease {
            token,
            steer: factory_steer.clone(),
        }) as Box<dyn SessionLease>)
    });
    let mut p = params();
    p.session_run = Some(factory);
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(test_templates(), false);
    let tctx = tool_ctx(&fx.dir);
    let opts = opts_for(base);
    let cancel = CancellationToken::new();
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_lease",
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "lease work"}),
        &tctx,
        &p,
        &cancel,
        &setup,
    )
    .await
    .expect("prepare");
    let child_id = prep.plan.job_id.clone();
    let permit = crate::kernel::turn::agent_executor::acquire_slot(20, &cancel)
        .await
        .expect("slot");
    crate::kernel::turn::agent_executor::submit(
        fx.store.clone(),
        &fx.sid,
        prep,
        &opts,
        &cancel,
        permit,
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    let lease_token = loop {
        if let Some((sid, token)) = acquired.lock().expect("acquired").first().cloned() {
            assert_eq!(sid, child_id);
            break token;
        }
        assert!(Instant::now() < deadline, "lease never acquired");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let row = crate::kernel::jobs::get(&child_id).expect("job row");
    assert_eq!(row.state, crate::kernel::jobs::JobState::Running);
    assert!(
        crate::kernel::jobs::push_steer(&child_id, "STEER-LEASE-MARKER".to_owned()),
        "running job has a steer handle (lease push)"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let seen = bodies.lock().expect("bodies").clone();
        if seen.iter().any(|b| b.contains("STEER-LEASE-MARKER")) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "steer never reached child: {seen:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    lease_token.cancel();
    let deadline = Instant::now() + Duration::from_secs(5);
    let done = loop {
        let taken = crate::kernel::jobs::take_completed(&fx.sid);
        if !taken.is_empty() {
            break taken;
        }
        assert!(Instant::now() < deadline, "cancelled report never enqueued");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(done[0].job_id, child_id);
    assert_eq!(done[0].status, "cancelled", "{:?}", done[0].content);
    let row = crate::kernel::jobs::get(&child_id).expect("job row after cancel");
    assert_eq!(row.state, crate::kernel::jobs::JobState::Cancelled);
    assert_eq!(row.outcome, Some(crate::kernel::jobs::JobOutcome::Killed));
    crate::kernel::jobs::remove(&child_id);
    server.abort();
}

async fn submit_wake_child(
    fx: &mut Fixture,
    wake_resp: Vec<u8>,
) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let bash_args =
        serde_json::to_string(&json!({"command": "sleep 0.3; printf done", "background": true}))
            .unwrap();
    let wake_resp = Arc::new(wake_resp);
    let (base, bodies, server) = start_mock_async(move |_body: String| {
        let counter = counter.clone();
        let bash_args = bash_args.clone();
        let wake_resp = wake_resp.clone();
        Box::pin(async move {
            match counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                0 => sse_resp(&tool_call_sse("call_bash", "bash", &bash_args)),
                1 => sse_resp(&text_sse("turn1 done")),
                _ => (*wake_resp).clone(),
            }
        })
    });
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(test_templates(), false);
    let cancel = CancellationToken::new();
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_wake",
        subagent::PROMPT_NAME,
        &json!({"preset": "worker", "task": "wake work"}),
        &tool_ctx(&fx.dir),
        &params(),
        &cancel,
        &setup,
    )
    .await
    .expect("prepare");
    let child_id = prep.plan.job_id.clone();
    let permit = crate::kernel::turn::agent_executor::acquire_slot(20, &cancel)
        .await
        .expect("slot");
    assert!(crate::kernel::turn::agent_executor::submit(
        fx.store.clone(),
        &fx.sid,
        prep,
        &opts_for(base),
        &cancel,
        permit
    ));
    (child_id, bodies, server)
}

async fn poll_one_report(sid: &str, job_id: &str) -> crate::kernel::jobs::CompletedAgent {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let done = crate::kernel::jobs::take_completed(sid);
        if let Some(r) = done.into_iter().find(|r| r.job_id == job_id) {
            return r;
        }
        assert!(Instant::now() < deadline, "report never landed");
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

#[tokio::test]
async fn executor_wake_round_after_bash_completion_reports_final() {
    let mut fx = fixture("agent-executor-wake");
    let (child_id, bodies, server) =
        submit_wake_child(&mut fx, sse_resp(&text_sse("FINAL REPORT"))).await;
    let report = poll_one_report(&fx.sid, &child_id).await;
    assert_eq!(report.content, "FINAL REPORT", "{}", report.content);
    assert!(report.wake, "parent not stopped: report wakes");
    assert_eq!(
        report.usage.input_tokens, 37,
        "usage sums both rounds: {:?}",
        report.usage
    );
    assert_eq!(report.usage.output_tokens, 17);
    assert!(
        crate::kernel::jobs::take_completed(&fx.sid).is_empty(),
        "exactly one CompletedAgent"
    );
    assert_eq!(
        crate::kernel::jobs::wake_state(&fx.sid),
        crate::kernel::jobs::WakeCheck::Quiescent
    );
    let seen = bodies.lock().expect("bodies").clone();
    assert!(
        seen.iter().any(|b| b.contains("bash-result")),
        "wake round injected bash-result"
    );
    crate::kernel::jobs::remove(&child_id);
    server.abort();
}

#[tokio::test]
async fn executor_wake_round_error_still_settles_error_report() {
    let mut fx = fixture("agent-executor-wake-err");
    let err_resp = http_response(
        "500 Internal Server Error",
        "content-type: application/json\r\n",
        r#"{"error":{"message":"boom"}}"#,
    );
    let (child_id, _bodies, server) = submit_wake_child(&mut fx, err_resp).await;
    let report = poll_one_report(&fx.sid, &child_id).await;
    assert_eq!(report.status, "error", "{}", report.content);
    assert_eq!(report.outcome, crate::kernel::jobs::JobOutcome::Error);
    assert!(
        report.content.contains("subagent job failed"),
        "{}",
        report.content
    );
    assert!(
        crate::kernel::jobs::take_completed(&fx.sid).is_empty(),
        "exactly one report"
    );
    assert_eq!(
        crate::kernel::jobs::get(&child_id).expect("row").outcome,
        Some(crate::kernel::jobs::JobOutcome::Error)
    );
    crate::kernel::jobs::remove(&child_id);
    server.abort();
}
