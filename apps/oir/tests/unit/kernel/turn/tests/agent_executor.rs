use super::*;
use crate::kernel::turn::{SessionLease, VecSteer};
use std::sync::Mutex as StdMutex;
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
            tr("CHILD TEXT")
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
    let (setup, p, tctx, opts) = executor_setup(&fx, &base, Some(factory));
    let cancel = CancellationToken::new();
    let (child_id, _submitted) = prep_and_submit(
        &mut fx,
        "call_lease",
        &json!({"preset":
    "worker", "task": "lease work"}),
        &tctx,
        &p,
        &cancel,
        &setup,
        &opts,
    )
    .await
    .expect("prepare");
    let __a0 = "lease never acquired";
    wait_until(|| !acquired.lock().expect("acquired").is_empty(), __a0).await;
    let (sid, lease_token) = acquired.lock().expect("acquired")[0].clone();
    assert_eq!(sid, child_id);
    let row = jobs::get(&child_id).expect("job row");
    assert_eq!(row.state, jobs::JobState::Running);
    assert!(jobs::push_steer(&child_id, "STEER-LEASE-MARKER".to_owned()));
    wait_until(
        || {
            bodies
                .lock()
                .expect("bodies")
                .iter()
                .any(|b| b.contains("STEER-LEASE-MARKER"))
        },
        "steer never reached child",
    )
    .await;
    lease_token.cancel();
    let done = take_completed_wait(&fx.sid, "cancelled report never enqueued").await;
    assert_eq!(done[0].job_id, child_id);
    assert_eq!(done[0].status, "cancelled");
    let row = jobs::get(&child_id).expect("job row after cancel");
    assert_eq!(row.state, jobs::JobState::Cancelled);
    assert_eq!(row.outcome, Some(jobs::JobOutcome::Killed));
    jobs::remove(&child_id);
    server.abort();
}
async fn submit_wake_child(
    fx: &mut Fixture,
    wake_resp: Vec<u8>,
) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let bash_args = json!({"command": "sleep 0.3; printf done", "background": true}).to_string();
    let (base, bodies, server) = counted_mock(vec![
        tc("call_bash", "bash", &bash_args),
        tr("turn1 done"),
        wake_resp,
    ]);
    let cancel = CancellationToken::new();
    let (child_id, submitted) = prep_and_submit_default(
        fx,
        "call_wake",
        &json!({"preset":
    "worker", "task": "wake work"}),
        &cancel,
        &opts_for(&base),
    )
    .await
    .expect("prepare");
    assert!(submitted);
    (child_id, bodies, server)
}
#[tokio::test]
async fn executor_wake_round_after_bash_completion_reports_final() {
    let mut fx = fixture("agent-executor-wake");
    let (child_id, bodies, server) = submit_wake_child(&mut fx, tr("FINAL REPORT")).await;
    let report = poll_report(&fx.sid, &child_id).await;
    assert_eq!(report.content, "FINAL REPORT");
    assert!(report.wake);
    assert_eq!(report.usage.input_tokens, 37);
    assert_eq!(report.usage.output_tokens, 17);
    assert_eq!(jobs::take_completed(&fx.sid).len(), 0);
    assert_eq!(jobs::wake_state(&fx.sid), jobs::WakeCheck::Quiescent);
    let seen = bodies.lock().expect("bodies").clone();
    assert!(seen.iter().any(|b| b.contains("bash-result")));
    jobs::remove(&child_id);
    server.abort();
}
#[tokio::test]
async fn executor_wake_round_error_still_settles_error_report() {
    let mut fx = fixture("agent-executor-wake-err");
    let __a0 = "500 Internal Server Error";
    let __a1 = "content-type: application/json\r\n";
    let err_resp = http_response(__a0, __a1, r#"{"error":{"message":"boom"}}"#);
    let (child_id, _bodies, server) = submit_wake_child(&mut fx, err_resp).await;
    let report = poll_report(&fx.sid, &child_id).await;
    assert_eq!(report.status, "error");
    assert_eq!(report.outcome, jobs::JobOutcome::Error);
    has(&report.content, "subagent job failed");
    assert_eq!(jobs::take_completed(&fx.sid).len(), 0);
    let __a = &jobs::get(&child_id).expect("row").outcome;
    let __b = &Some(jobs::JobOutcome::Error);
    assert_eq!(__a, __b);
    jobs::remove(&child_id);
    server.abort();
}
