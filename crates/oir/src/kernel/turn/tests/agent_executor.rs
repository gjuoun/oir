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
