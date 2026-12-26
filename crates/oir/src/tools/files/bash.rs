use std::process::ExitStatus;

use serde_json::Value;

use crate::tools::shell::{BlockingResult, run_blocking};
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
                        "[job {} pid {}]\nIts completion (or kill) arrives as a <bash-result job-id=\"{}\"> message; DO NOT POLL — use process only for a one-off status check or kill.",
                        handle.id, handle.pid, handle.id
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
    match run_blocking(command, &ctx.cwd, ctx.session.clone(), timeout_ms).await {
        Ok(BlockingResult::Completed { output, exit_code }) => {
            let text_bytes = output;
            let text = String::from_utf8_lossy(&text_bytes);
            let sep = if !text.is_empty() && !text.ends_with('\n') {
                "\n"
            } else {
                ""
            };
            ToolOutput {
                content: format!("{text}{sep}[exit code {exit_code}]"),
                is_error: exit_code != 0,
                change: None,
                images: Vec::new(),
            }
        }
        Ok(BlockingResult::Background { handle, timeout_ms }) => ToolOutput::ok(format!(
            "[job {} pid {}]\nStill running after {timeout_ms} ms — moved to background; its completion arrives as a <bash-result job-id=\"{}\"> message; DO NOT POLL.",
            handle.id, handle.pid, handle.id
        )),
        Err(err) => ToolOutput::err(err),
    }
}

/// The blocking bash deadline: fixed at 30 s. `ctx.bash_timeout_ms` is an
/// internal unit-test seam only (production keeps it None); a per-call
/// `timeout_ms` is ignored — the model cannot extend the deadline.
pub(crate) fn blocking_timeout_ms(ctx: &ToolCtx) -> i64 {
    ctx.bash_timeout_ms
        .map_or(DEFAULT_BASH_TIMEOUT_MS, i64::from)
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
