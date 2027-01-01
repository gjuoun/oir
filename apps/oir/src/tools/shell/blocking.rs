use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::jobs::{JobHandle, push_job, shell_command, spawn_reader};
use crate::tools::files::{Capture, exit_code};

fn capture_text(output: &Arc<Mutex<Capture>>) -> Vec<u8> {
    output
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .text()
}

/// Outcome of a blocking shell call: it finished in time, its timeout
/// fired (killed group), an external kill stopped it, or the blocking
/// deadline passed with the child still alive and it was handed to the
/// job registry.
pub(crate) enum BlockingResult {
    Completed {
        output: Vec<u8>,
        exit_code: i32,
    },
    TimedOut {
        output: Vec<u8>,
        exit_code: i32,
        timeout_ms: u64,
    },
    Killed {
        output: Vec<u8>,
        exit_code: i32,
    },
    Background {
        handle: JobHandle,
        timeout_ms: i64,
    },
}

#[derive(Clone, Copy)]
struct WaitResult {
    code: i32,
    killed: bool,
    timed_out: bool,
}

enum AfterDeadline {
    Ready(WaitResult),
    Timeout,
    Promote,
}

struct WaiterState {
    result: Option<WaitResult>,
    promoted: Option<String>,
    tx: Option<tokio::sync::oneshot::Sender<WaitResult>>,
}

fn map_wait(
    res: WaitResult,
    output: &Arc<Mutex<Capture>>,
    job_timeout_ms: Option<u64>,
) -> BlockingResult {
    let output = capture_text(output);
    if res.timed_out {
        BlockingResult::TimedOut {
            output,
            exit_code: res.code,
            timeout_ms: job_timeout_ms.unwrap_or(0),
        }
    } else if res.killed {
        BlockingResult::Killed {
            output,
            exit_code: res.code,
        }
    } else {
        BlockingResult::Completed {
            output,
            exit_code: res.code,
        }
    }
}

/// Runs a blocking shell call with a deadline. The job is registered at
/// spawn (owner-visible, killable by stop/cascade). At the deadline: if
/// the per-call job timeout expired first, the process group is killed
/// and the call returns TimedOut; otherwise the running child, reader
/// and capture are adopted by the job registry as a notify=true job.
pub(crate) async fn run_blocking(
    command: &str,
    cwd: &Path,
    owner_session: Option<String>,
    timeout_ms: i64,
    job_timeout_ms: Option<u64>,
) -> Result<BlockingResult, String> {
    let job_timeout_ms = job_timeout_ms.filter(|ms| crate::kernel::jobs::valid_timeout_ms(*ms));
    let started = Instant::now();
    let __c1 = shell_command(command, cwd).spawn();
    let mut child = __c1.map_err(|err| format!("failed to start shell: {err}"))?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let output = Arc::new(Mutex::new(Capture::default()));
    let kill_requested = Arc::new(AtomicBool::new(false));
    let id = match push_job(
        command,
        pid,
        owner_session,
        output.clone(),
        kill_requested.clone(),
        true,
        started,
        job_timeout_ms,
        true,
    ) {
        Ok(id) => id,
        Err(err) => {
            kill_group_sync(pid);
            let _ = child.wait();
            return Err(err);
        }
    };
    if let Some(deadline) =
        job_timeout_ms.and_then(|ms| started.checked_add(Duration::from_millis(ms)))
    {
        super::tail::spawn_watchdog(id.clone(), deadline);
    }
    let reader = spawn_reader(stdout, output.clone());
    let (tx, mut rx) = tokio::sync::oneshot::channel();
    let state = Arc::new(Mutex::new(WaiterState {
        result: None,
        promoted: None,
        tx: Some(tx),
    }));
    let waiter_state = state.clone();
    let waiter_kill = kill_requested.clone();
    let waiter_id = id.clone();
    thread::spawn(move || {
        let status = child.wait().ok();
        let code = exit_code(status);
        let _ = reader.join();
        let mut st = waiter_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if st.promoted.is_some() {
            drop(st);
            super::finish::record_finished(&waiter_id, code, waiter_kill.load(Ordering::SeqCst));
            return;
        }
        // B4/S1: foreground completion settles under the shell lock with
        // notify=false/notified=true and returns the authoritative flags.
        let (killed, timed_out) = super::finish::record_finished_foreground(&waiter_id, code);
        let res = WaitResult {
            code,
            killed,
            timed_out,
        };
        st.result = Some(res);
        if let Some(tx) = st.tx.take() {
            let _ = tx.send(res);
        }
    });
    let blocking_wait = Duration::from_millis(u64::try_from(timeout_ms).unwrap_or(0));
    let job_wait = job_timeout_ms.map(Duration::from_millis);
    let timeout_is_first = job_wait.is_some_and(|jd| jd <= blocking_wait);
    let wait = match job_wait {
        Some(jd) => blocking_wait.min(jd),
        None => blocking_wait,
    };
    if let Ok(res) = tokio::time::timeout(wait, &mut rx).await {
        let res = res.unwrap_or(WaitResult {
            code: -1,
            killed: false,
            timed_out: false,
        });
        return Ok(map_wait(res, &output, job_timeout_ms));
    }
    let action = {
        let mut st = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(res) = st.result {
            AfterDeadline::Ready(res)
        } else if timeout_is_first {
            AfterDeadline::Timeout
        } else {
            st.promoted = Some(id.clone());
            super::tail::mark_background(&id);
            AfterDeadline::Promote
        }
    };
    match action {
        AfterDeadline::Ready(res) => Ok(map_wait(res, &output, job_timeout_ms)),
        AfterDeadline::Timeout => {
            super::tail::timeout_job(&id);
            let res = rx.await.unwrap_or(WaitResult {
                code: -1,
                killed: true,
                timed_out: true,
            });
            Ok(map_wait(res, &output, job_timeout_ms))
        }
        AfterDeadline::Promote => Ok(BlockingResult::Background {
            handle: JobHandle { id, pid },
            timeout_ms,
        }),
    }
}

pub(super) fn kill_group_sync(pid: u32) {
    #[cfg(unix)]
    {
        let target = format!("-{pid}");
        let _ = std::process::Command::new("kill")
            .args(["-s", "KILL", "--", &target])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
    }
}
