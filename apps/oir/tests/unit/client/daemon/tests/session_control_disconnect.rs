//! Run-connection disconnect (OIR-180 Step 9): abort kills the session's
//! jobs, marks it stopped, and starts no detached wake turn.
use super::tests::{fixture, serve_replies, sse_text, sse_tool};
use crate::client::daemon::proto::RunOverrides;
use crate::client::daemon::test_support::{assert_bash_killed, drive_until_bash, run_req};
use crate::kernel::jobs::WakeCheck;
use std::net::TcpListener;
use std::time::Duration;
#[tokio::test]
async fn run_disconnect_kills_bash_job_and_starts_no_wake() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let f = fixture("disconnect", &format!("http://127.0.0.1:{port}/v1"));
    let pidfile = f.tree.work().join("pid");
    let command = format!("echo $$ > {}; sleep 30", pidfile.display());
    let bodies = serve_replies(listener, false, move |n, _| {
        if n == 0 {
            sse_tool(
                "bash",
                &serde_json::json!({"command": command.clone(), "background": true}),
            )
        } else {
            sse_text("waiting")
        }
    });
    let (cfg, req) = run_req(&f.tree, &f.shared, RunOverrides::default());
    let log = f.tree.cfg().join("disconnect.log");
    let __a0 = Some((bodies.clone(), 2));
    let sid = drive_until_bash(f.shared.clone(), cfg, req, log, pidfile.clone(), __a0).await;
    assert_bash_killed(&f.shared, &sid, &pidfile);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let seen = bodies.lock().unwrap().clone();
    assert_eq!(seen.len(), 2, "no detached wake turn: {}", seen.len());
    let __a = crate::kernel::jobs::wake_state(&sid);
    let __b = WakeCheck::Quiescent;
    assert_eq!(__a, __b, "silent disconnect kill leaves no pending wake");
    drop(f.tree);
}
