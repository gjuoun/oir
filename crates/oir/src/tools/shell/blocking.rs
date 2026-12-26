use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use super::jobs::{JobHandle, push_job, record_finished, shell_command, spawn_reader};
use crate::tools::files::{Capture, exit_code};

fn capture_text(output: &Arc<Mutex<Capture>>) -> Vec<u8> {
    output
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .text()
}

/// Outcome of a blocking shell call: it finished in time, or the deadline
/// passed with the child still alive and it was handed to the job registry.
pub(crate) enum BlockingResult {
    Completed { output: Vec<u8>, exit_code: i32 },
    Background { handle: JobHandle, timeout_ms: i64 },
}

struct WaiterState {
    result: Option<i32>,
    promoted: Option<String>,
    tx: Option<tokio::sync::oneshot::Sender<i32>>,
}

/// Runs a blocking shell call with a deadline. If the child is still alive at
/// the deadline it is not killed: the running child, its reader and its
/// captured output are adopted by the job registry as a notify=true background
/// job owned by `owner_session`.
pub(crate) async fn run_blocking(
    command: &str,
    cwd: &Path,
    owner_session: Option<String>,
    timeout_ms: i64,
) -> Result<BlockingResult, String> {
    let mut child = shell_command(command, cwd)
        .spawn()
        .map_err(|err| format!("failed to start shell: {err}"))?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let output = Arc::new(Mutex::new(Capture::default()));
    let kill_requested = Arc::new(AtomicBool::new(false));
    let reader = spawn_reader(stdout, output.clone());
    let (tx, rx) = tokio::sync::oneshot::channel();
    let state = Arc::new(Mutex::new(WaiterState {
        result: None,
        promoted: None,
        tx: Some(tx),
    }));
    let waiter_state = state.clone();
    let waiter_kill = kill_requested.clone();
    thread::spawn(move || {
        let status = child.wait().ok();
        let code = exit_code(status);
        let _ = reader.join();
        let promoted = {
            let mut st = waiter_state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(id) = st.promoted.clone() {
                Some(id)
            } else {
                st.result = Some(code);
                if let Some(tx) = st.tx.take() {
                    let _ = tx.send(code);
                }
                None
            }
        };
        if let Some(id) = promoted {
            record_finished(&id, code, waiter_kill.load(Ordering::SeqCst));
        }
    });
    let deadline = Duration::from_millis(u64::try_from(timeout_ms).unwrap_or(0));
    match tokio::time::timeout(deadline, rx).await {
        Ok(Ok(code)) => {
            return Ok(BlockingResult::Completed {
                output: capture_text(&output),
                exit_code: code,
            });
        }
        Ok(Err(_)) => {
            return Ok(BlockingResult::Completed {
                output: capture_text(&output),
                exit_code: -1,
            });
        }
        Err(_) => {}
    }
    let mut st = state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(code) = st.result {
        drop(st);
        return Ok(BlockingResult::Completed {
            output: capture_text(&output),
            exit_code: code,
        });
    }
    match push_job(
        command,
        pid,
        owner_session,
        output.clone(),
        kill_requested,
        true,
    ) {
        Ok(id) => {
            st.promoted = Some(id.clone());
            drop(st);
            Ok(BlockingResult::Background {
                handle: JobHandle { id, pid },
                timeout_ms,
            })
        }
        Err(err) => {
            drop(st);
            kill_group_sync(pid);
            Err(err)
        }
    }
}

fn kill_group_sync(pid: u32) {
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
