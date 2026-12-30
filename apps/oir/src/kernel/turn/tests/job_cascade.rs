//! job_kill cascade proof (OIR-180 Step 7): killing an agent job kills
//! the bash child it owns and the parent gets exactly one killed report.

use super::*;
#[tokio::test(flavor = "current_thread")]
async fn job_kill_cascades_to_child_bash_and_yields_one_report() {
    use crate::kernel::jobs::{JobKind, JobOutcome, JobState};
    let fx = fixture("jobctl-cascade");
    let parent = fx.sid.clone();
    let id = "jobctl-cascade-child";
    crate::kernel::jobs::remove(id);
    assert!(crate::kernel::jobs::register(
        crate::kernel::jobs::JobSpec {
            id: id.to_owned(),
            kind: JobKind::Agent,
            state: JobState::Running,
            name: String::new(),
            notify: true,
            owner_sid: parent.clone(),
            timeout_ms: None,
        }
    ));
    let token = tokio_util::sync::CancellationToken::new();
    crate::kernel::jobs::set_cancel(id, token.clone());
    crate::kernel::jobs::enqueue_completed(crate::kernel::jobs::CompletedAgent {
        parent_sid: parent.clone(),
        job_id: id.to_owned(),
        template_name: "worker".to_owned(),
        template_description: "test".to_owned(),
        status: "cancelled".to_owned(),
        name: String::new(),
        outcome: JobOutcome::Killed,
        content: "STALE".to_owned(),
        report_path: String::new(),
        usage: crate::kernel::llm::Usage::default(),
        wake: true,
    });
    let bash = crate::tools::shell::spawn_background(
        "printf started; sleep 30",
        &std::env::temp_dir(),
        Some(id.to_owned()),
        false,
    )
    .expect("bash child");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Some(d) = crate::kernel::jobs::get(&bash.id)
            && d.owner_sid == id
            && d.state == JobState::Running
        {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "bash row missing");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let mut store = fx.store.clone();
    crate::tools::shell::reset_poll_count(&parent);
    let ack = crate::kernel::turn::job_control::job_kill(&mut store, &parent, id)
        .await
        .expect("kill");
    assert!(ack.contains("Kill sent"), "{ack}");
    assert!(token.is_cancelled());
    assert!(
        crate::kernel::jobs::take_completed(&parent).is_empty(),
        "stale pending report discarded"
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let d = crate::kernel::jobs::get(&bash.id).expect("bash row");
        if d.state == JobState::Cancelled {
            assert_eq!(d.outcome, Some(JobOutcome::Killed));
            break;
        }
        assert!(std::time::Instant::now() < deadline, "bash alive: {d:?}");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(crate::kernel::jobs::settle_agent(
        id,
        JobState::Cancelled,
        JobOutcome::Killed,
        "t".to_owned(),
        crate::kernel::jobs::CompletedAgent {
            parent_sid: parent.clone(),
            job_id: id.to_owned(),
            template_name: "worker".to_owned(),
            template_description: "test".to_owned(),
            status: "cancelled".to_owned(),
            name: String::new(),
            outcome: JobOutcome::Killed,
            content: "CANCELLED".to_owned(),
            report_path: String::new(),
            usage: crate::kernel::llm::Usage::default(),
            wake: true,
        }
    ));
    let reports = crate::kernel::jobs::take_completed(&parent);
    assert_eq!(reports.len(), 1, "exactly one report: {reports:?}");
    assert_eq!(reports[0].outcome, JobOutcome::Killed);
    crate::kernel::jobs::remove(id);
}
