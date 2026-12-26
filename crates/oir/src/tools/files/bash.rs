use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};

use super::capture::Capture;
use crate::tools::{ToolCtx, ToolOutput};

const DEFAULT_BASH_TIMEOUT_MS: i64 = 30_000;

pub(crate) async fn bash(input: &Value, ctx: &ToolCtx) -> ToolOutput {
    let command = input.get("command").and_then(Value::as_str).unwrap_or("");
    if command.is_empty() {
        return ToolOutput::err("command is required");
    }
    let background = input
        .get("background")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || input
            .get("run_in_background")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    if background {
        let notify = input.get("notify").and_then(Value::as_bool).unwrap_or(true);
        // Starting a background job only forks the shell and registers two
        // watcher threads; nothing waits on the child here.
        return match crate::tools::shell::spawn_background(
            command,
            &ctx.cwd,
            ctx.session.clone(),
            notify,
        ) {
            Ok(handle) => {
                let text = if notify {
                    format!(
                        "[job {} pid {}]\nIts completion (or kill) arrives as a <harness-note> message; do not poll — use process only for a one-off status check or kill.",
                        handle.id, handle.pid
                    )
                } else {
                    format!(
                        "[job {} pid {}]\nUse process {{action: \"status\", job_id: \"{}\"}} to read output.",
                        handle.id, handle.pid, handle.id
                    )
                };
                ToolOutput::ok(text)
            }
            Err(err) => ToolOutput::err(err),
        };
    }
    // write_paths is part of the oi schema; M1 has no OS sandbox, so it is ignored.
    let timeout_ms = blocking_timeout_ms(ctx);
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/bin/sh".to_string());
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c")
        .arg("exec 2>&1; exec \"$1\" -c \"$2\"")
        .arg("oir-shell")
        .arg(&shell)
        .arg(command)
        .current_dir(&ctx.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => return ToolOutput::err(format!("failed to start shell: {err}")),
    };
    let pid = child.id();
    let stdout = child.stdout.take();
    let reader = tokio::spawn(async move {
        let mut capture = Capture::default();
        if let Some(mut stdout) = stdout {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                match stdout.read(&mut buf).await {
                    Ok(0) => break,
                    Ok(n) => capture.add(&buf[..n]),
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
        capture
    });
    let limit = Duration::from_millis(u64::try_from(timeout_ms).unwrap_or(0));
    let mut timed_out = false;
    let status = if let Ok(res) = tokio::time::timeout(limit, child.wait()).await {
        res.ok()
    } else {
        timed_out = true;
        kill_process_group(&mut child, pid).await;
        child.wait().await.ok()
    };
    let capture = reader.await.unwrap_or_default();
    let text_bytes = capture.text();
    let text = String::from_utf8_lossy(&text_bytes);
    if timed_out {
        return ToolOutput::err(format!(
            "{text}\n[timed out after {timeout_ms} ms; process group killed — long-running command: bash({{command, background: true}}); the result arrives as a message when it finishes, do not poll]"
        ));
    }
    let code = exit_code(status);
    let sep = if !text.is_empty() && !text.ends_with('\n') {
        "\n"
    } else {
        ""
    };
    ToolOutput {
        content: format!("{text}{sep}[exit code {code}]"),
        is_error: code != 0,
        change: None,
        images: Vec::new(),
    }
}

/// The blocking bash deadline: fixed at 30 s. `ctx.bash_timeout_ms` is an
/// internal unit-test seam only (production keeps it None); a per-call
/// `timeout_ms` is ignored — the model cannot extend the deadline.
pub(crate) fn blocking_timeout_ms(ctx: &ToolCtx) -> i64 {
    ctx.bash_timeout_ms
        .map_or(DEFAULT_BASH_TIMEOUT_MS, i64::from)
}

async fn kill_process_group(child: &mut Child, pid: Option<u32>) {
    #[cfg(unix)]
    {
        let mut killed = false;
        if let Some(pid) = pid {
            let target = format!("-{pid}");
            killed = Command::new("kill")
                .args(["-s", "KILL", "--", &target])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await
                .is_ok_and(|status| status.success());
        }
        if !killed {
            let _ = child.start_kill();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        let _ = child.start_kill();
    }
}

pub(crate) fn exit_code(status: Option<ExitStatus>) -> i32 {
    let Some(status) = status else {
        return -1;
    };
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        128 + status.signal().unwrap_or(0)
    }
    #[cfg(not(unix))]
    {
        -1
    }
}
