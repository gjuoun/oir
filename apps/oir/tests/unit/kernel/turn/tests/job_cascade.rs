use super::*;
use crate::kernel::jobs::{JobKind, JobOutcome, JobState};
use crate::kernel::mcp::tests::fixtures::completed_agent;
#[tokio::test(flavor = "current_thread")]
async fn job_kill_cascades_to_child_bash_and_yields_one_report() {
    let fx = fixture("jobctl-cascade");
    let parent = fx.sid.clone();
    let id = "jobctl-cascade-child";
    jobs::remove(id);
    assert!(jobs::register(job_spec(
        id,
        JobKind::Agent,
        JobState::Running,
        &parent
    )));
    let token = CancellationToken::new();
    jobs::set_cancel(id, token.clone());
    jobs::enqueue_completed({
        let mut c = completed_agent(&parent, id, "STALE");
        c.template_description = "test".to_owned();
        c
    });
    let __a0 = "printf started; sleep 30";
    let __a1 = &std::env::temp_dir();
    let __a2 = Some(id.to_owned());
    let bash = shell::spawn_background(__a0, __a1, __a2, false).expect("bash child");
    wait_until(
        || jobs::get(&bash.id).is_some_and(|d| d.owner_sid == id && d.state == JobState::Running),
        "bash row missing",
    )
    .await;
    let mut store = fx.store.clone();
    shell::reset_poll_count(&parent);
    let __g0 = crate::kernel::turn::job_control::job_kill(&mut store, &parent, id).await;
    let ack = __g0.expect("kill");
    has(&ack, "Kill sent");
    assert!(token.is_cancelled());
    assert_eq!(jobs::take_completed(&parent).len(), 0);
    wait_until(
        || jobs::get(&bash.id).is_some_and(|d| d.state == JobState::Cancelled),
        "bash alive",
    )
    .await;
    let __a = &jobs::get(&bash.id).expect("bash row").outcome;
    let __b = &Some(JobOutcome::Killed);
    assert_eq!(__a, __b);
    assert!(jobs::settle_agent(
        id,
        JobState::Cancelled,
        JobOutcome::Killed,
        "t".to_owned(),
        {
            let mut c = completed_agent(&parent, id, "CANCELLED");
            c.template_description = "test".to_owned();
            c
        }
    ));
    let reports = jobs::take_completed(&parent);
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].outcome, JobOutcome::Killed);
    jobs::remove(id);
}
