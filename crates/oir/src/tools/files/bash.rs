use std::io::Read;
use std::process::{Child, Command as ProcessCommand, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::capture::Capture;
use crate::tools::{ToolCtx, ToolOutput};

const DEFAULT_BASH_TIMEOUT_MS: i64 = 120_000;

const MAX_BASH_TIMEOUT_MS: i64 = 1_800_000;

pub(crate) fn bash(input: &Value, ctx: &ToolCtx) -> ToolOutput {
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
        return match crate::tools::shell::spawn_background(command, &ctx.cwd, ctx.session.clone()) {
            Ok(handle) => ToolOutput::ok(format!(
                "[job {} pid {}]\nUse process {{action: \"status\", job_id: \"{}\"}} to read output.",
                handle.id, handle.pid, handle.id
            )),
            Err(err) => ToolOutput::err(err),
        };
    }
    // write_paths is part of the oi schema; M1 has no OS sandbox, so it is ignored.
    let timeout_ms = input
        .get("timeout_ms")
        .and_then(Value::as_i64)
        .unwrap_or_else(|| {
            ctx.bash_timeout_ms
                .map_or(DEFAULT_BASH_TIMEOUT_MS, i64::from)
        })
        .clamp(1, MAX_BASH_TIMEOUT_MS);
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/bin/sh".to_string());
    let mut cmd = ProcessCommand::new("/bin/sh");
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
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => return ToolOutput::err(format!("failed to start shell: {err}")),
    };
    let stdout = child.stdout.take();
    let reader = thread::spawn(move || {
        let mut capture = Capture::default();
        if let Some(mut stdout) = stdout {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => capture.add(&buf[..n]),
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
        capture
    });
    let started = Instant::now();
    let limit = Duration::from_millis(u64::try_from(timeout_ms).unwrap_or(0));
    let mut finished: Option<ExitStatus> = None;
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                finished = Some(status);
                break;
            }
            Ok(None) => {}
            Err(_) => break,
        }
        if started.elapsed() >= limit {
            timed_out = true;
            kill_process_group(&mut child);
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let capture = reader.join().unwrap_or_default();
    let status = if finished.is_some() {
        finished
    } else {
        child.wait().ok()
    };
    let text_bytes = capture.text();
    let text = String::from_utf8_lossy(&text_bytes);
    if timed_out {
        return ToolOutput::err(format!(
            "{text}\n[timed out after {timeout_ms} ms; process group killed]"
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

fn kill_process_group(child: &mut Child) {
    #[cfg(unix)]
    {
        let pgid = format!("-{}", child.id());
        let killed = ProcessCommand::new("kill")
            .args(["-s", "KILL", "--", &pgid])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if !killed {
            let _ = child.kill();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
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
