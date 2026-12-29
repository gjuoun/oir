use std::process::ExitStatus;

use serde_json::Value;

use crate::tools::shell::{BlockingResult, run_blocking};
use crate::tools::{ToolCtx, ToolOutput};

const DEFAULT_BASH_TIMEOUT_MS: i64 = 30_000;

/// Foreground probe for known-long commands: finish within 5 s and the call
/// still returns output in-script; otherwise the job moves to the background
/// 25 s sooner than the generic 30 s cap (see `foreground_timeout_ms`).
const LONG_COMMAND_PROBE_MS: i64 = 5_000;

/// Substrings that mark a command as known-long. In r27, 6 of the 12
/// thirty-second foreground stalls were a cargo test/build/check or a repo /
/// feature gate run in the foreground despite the `background: true` guidance.
const KNOWN_LONG_MARKERS: [&str; 6] = [
    "cargo test",
    "cargo build",
    "cargo check",
    "cargo clippy",
    "scripts/check.sh",
    "feature-gate",
];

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
    let call_timeout_ms = match input.get("timeout_ms") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_u64() {
            Some(ms) if crate::kernel::jobs::valid_timeout_ms(ms) => Some(ms),
            _ => return ToolOutput::err("timeout_ms must be a positive integer within bounds"),
        },
    };
    if background {
        let notify = input.get("notify").and_then(Value::as_bool).unwrap_or(true);
        // Starting a background job only forks the shell and registers two
        // watcher threads; nothing waits on the child here.
        return match crate::tools::shell::spawn_background_with_timeout(
            command,
            &ctx.cwd,
            ctx.session.clone(),
            notify,
            call_timeout_ms,
        ) {
            Ok(handle) => {
                let text = if notify {
                    format!(
                        "[job {} pid {}]\nIts completion (or kill) arrives as a <bash-result job-id=\"{}\"> message (with the last 50 lines / ≤6,000 chars of output); DO NOT POLL — use process only for a one-off status check or kill.",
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
    // A foreground `sleep` is a pure wait: reject it so the model ends its
    // turn instead of burning the 30 s blocking slot (the harness resumes it
    // when the background job completes).
    if foreground_sleep(command) {
        return ToolOutput::err(
            "foreground sleep is not allowed — end your turn; the harness resumes you when the background job completes (use process {action: \"status\"} for a one-off check, or pass background: true).",
        );
    }
    // write_paths is part of the oi schema; M1 has no OS sandbox, so it is ignored.
    let timeout_ms = foreground_timeout_ms(command, ctx);
    match run_blocking(
        command,
        &ctx.cwd,
        ctx.session.clone(),
        timeout_ms,
        call_timeout_ms,
    )
    .await
    {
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
        Ok(BlockingResult::TimedOut {
            output,
            exit_code,
            timeout_ms,
        }) => {
            let text = String::from_utf8_lossy(&output);
            let sep = if !text.is_empty() && !text.ends_with('\n') {
                "\n"
            } else {
                ""
            };
            ToolOutput {
                content: format!(
                    "{text}{sep}[timeout after {timeout_ms} ms; process group killed (exit code {exit_code})]"
                ),
                is_error: true,
                change: None,
                images: Vec::new(),
            }
        }
        Ok(BlockingResult::Killed { output, exit_code }) => {
            let text = String::from_utf8_lossy(&output);
            let sep = if !text.is_empty() && !text.ends_with('\n') {
                "\n"
            } else {
                ""
            };
            ToolOutput {
                content: format!("{text}{sep}[killed (exit code {exit_code})]"),
                is_error: true,
                change: None,
                images: Vec::new(),
            }
        }
        Ok(BlockingResult::Background { handle, timeout_ms }) => ToolOutput::ok(format!(
            "[job {} pid {}]\nStill running after {timeout_ms} ms — moved to background; its completion arrives as a <bash-result job-id=\"{}\"> message (with the last 50 lines / ≤6,000 chars of output); DO NOT POLL.",
            handle.id, handle.pid, handle.id
        )),
        Err(err) => ToolOutput::err(err),
    }
}

/// True when a foreground command starts with `sleep <n>` of at least two
/// seconds (or an unparsable sleep argument): a pure wait that belongs in the
/// turn-ending path instead of the blocking slot.
fn foreground_sleep(command: &str) -> bool {
    let mut words = command.split_whitespace();
    if words.next() != Some("sleep") {
        return false;
    }
    let Some(arg) = words.next() else {
        return true;
    };
    // Drop trailing shell punctuation (`;`, `&&`, `)`, …) so `sleep 0.1; echo ok`
    // parses as 0.1 s rather than an unknown unit.
    let arg = arg.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.');
    let cut = arg
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(arg.len());
    let (num, unit) = arg.split_at(cut);
    let Ok(secs) = num.parse::<f64>() else {
        return true;
    };
    let scale = match unit {
        "" | "s" => 1.0,
        "m" => 60.0,
        "h" => 3600.0,
        "d" => 86_400.0,
        _ => return true,
    };
    secs * scale >= 2.0
}

/// The blocking bash deadline: fixed at 30 s. `ctx.bash_timeout_ms` is an
/// internal unit-test seam only (production keeps it None); per-call
/// `timeout_ms` is a separate job timeout that kills the process group
/// and settles cancelled/timeout (foreground returns a timeout result).
pub(crate) fn blocking_timeout_ms(ctx: &ToolCtx) -> i64 {
    ctx.bash_timeout_ms
        .map_or(DEFAULT_BASH_TIMEOUT_MS, i64::from)
}

/// The foreground deadline for one call: the internal test seam wins when
/// set; a known-long command gets the 5 s probe so a still-running job is
/// handed back (and the model can move on) sooner; everything else keeps the
/// fixed 30 s cap. A false marker hit only shortens the probe — the job still
/// moves to the background with its output captured.
fn foreground_timeout_ms(command: &str, ctx: &ToolCtx) -> i64 {
    if ctx.bash_timeout_ms.is_some() {
        return blocking_timeout_ms(ctx);
    }
    if KNOWN_LONG_MARKERS.iter().any(|m| command.contains(m)) {
        LONG_COMMAND_PROBE_MS
    } else {
        blocking_timeout_ms(ctx)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_long_commands_get_the_5s_probe() {
        let ctx = ToolCtx::default();
        for command in [
            "cargo test -p oir -- context_effective_threshold 2>&1 | tail -50",
            "cargo build -p oir > /tmp/oir-build.log 2>&1",
            "cargo check -p oir --all-targets 2>&1 | tail -20",
            "cargo clippy -p oir",
            "OI_SRC=/x bash scripts/check.sh",
            "bun run scripts/feature-gate.ts . 113 build",
        ] {
            assert_eq!(
                foreground_timeout_ms(command, &ctx),
                LONG_COMMAND_PROBE_MS,
                "{command}"
            );
        }
    }

    #[test]
    fn ordinary_commands_keep_the_30s_cap() {
        let ctx = ToolCtx::default();
        for command in ["echo ok", "grep -rn foo crates", "sleep 0.1; echo ok"] {
            assert_eq!(
                foreground_timeout_ms(command, &ctx),
                DEFAULT_BASH_TIMEOUT_MS,
                "{command}"
            );
        }
    }

    #[test]
    fn test_seam_wins_over_the_long_probe() {
        let ctx = ToolCtx {
            bash_timeout_ms: Some(150),
            ..Default::default()
        };
        assert_eq!(foreground_timeout_ms("cargo test -p oir", &ctx), 150);
    }
}
