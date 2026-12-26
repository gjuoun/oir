use std::process::Stdio;
use std::time::Duration;

use serde_json::{Map, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command as ProcessCommand};

use super::run::merge;
use super::types::{HookCtx, HookEvent, HookSpec, MAX_HOOK_OUTPUT};

#[cfg(unix)]
const DEFAULT_SHELL: &str = "/bin/sh";
#[cfg(not(unix))]
const DEFAULT_SHELL: &str = "sh";

#[derive(Debug)]
pub(super) struct ShellResult {
    code: i32,
    stdout: String,
    stderr: String,
    timed_out: bool,
}

/// Maps one shell hook result onto the merged answer and notices
/// (oi shellDone / plainOutput).
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_result(
    merged: &mut Map<String, Value>,
    payload: &mut Value,
    stopped: &mut bool,
    notices: &mut Vec<String>,
    event: HookEvent,
    spec: &HookSpec,
    res: &ShellResult,
) {
    let event_name = event.as_str();
    let out = res.stdout.trim().to_owned();
    let err = res.stderr.trim().to_owned();
    let label = first_line(&spec.command, 80);
    if res.timed_out {
        notices.push(format!("{event_name} hook timed out: {label}"));
        return;
    }
    if res.code == 0 {
        if !out.is_empty() {
            if out.starts_with('{') {
                match serde_json::from_str::<Value>(&out) {
                    Ok(answer) => merge(merged, payload, &answer, stopped),
                    Err(_) => plain_output(merged, payload, stopped, notices, event, &out),
                }
            } else {
                plain_output(merged, payload, stopped, notices, event, &out);
            }
        }
    } else if res.code == 2 {
        let why = if !err.is_empty() {
            err
        } else if !out.is_empty() {
            out
        } else {
            "blocked by hook".to_owned()
        };
        let field = match event {
            HookEvent::BeforeTool => Some("deny"),
            HookEvent::UserPrompt => Some("block"),
            HookEvent::Stop => Some("continue"),
            HookEvent::AfterTool => Some("append"),
            HookEvent::SessionStart | HookEvent::Notification => None,
        };
        match field {
            Some(key) => {
                let mut obj = Map::new();
                obj.insert(key.to_owned(), Value::String(why));
                merge(merged, payload, &Value::Object(obj), stopped);
            }
            None => notices.push(format!("{event_name} hook: {}", first_line(&why, 300))),
        }
    } else {
        let sep = if err.is_empty() { "" } else { ": " };
        notices.push(format!(
            "{event_name} hook failed (exit {}): {label}{sep}{}",
            res.code,
            first_line(&err, 200)
        ));
    }
}

fn plain_output(
    merged: &mut Map<String, Value>,
    payload: &mut Value,
    stopped: &mut bool,
    notices: &mut Vec<String>,
    event: HookEvent,
    out: &str,
) {
    match event {
        HookEvent::SessionStart | HookEvent::UserPrompt => {
            let mut obj = Map::new();
            obj.insert("context".to_owned(), Value::String(out.to_owned()));
            merge(merged, payload, &Value::Object(obj), stopped);
        }
        _ => notices.push(format!("{} hook: {}", event.as_str(), first_line(out, 300))),
    }
}

/// Runs one hook command: payload on stdin, stdout and stderr captured
/// separately, capped at 1 MiB each.
pub(super) async fn run_shell(
    spec: &HookSpec,
    event: HookEvent,
    payload: &Value,
    tool: &str,
    ctx: &HookCtx<'_>,
    stdin_text: &str,
) -> ShellResult {
    let shell = std::env::var("OIR_SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("SHELL").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| DEFAULT_SHELL.to_owned());
    let mut cmd = ProcessCommand::new(&shell);
    cmd.arg("-c")
        .arg(&spec.command)
        .current_dir(ctx.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("OIR_HOOK_EVENT", event.as_str())
        .env("OIR_SESSION_ID", ctx.session_id);
    if !tool.is_empty() {
        cmd.env("OIR_TOOL_NAME", tool);
    }
    if let Some(file) = payload
        .get("input")
        .and_then(|i| i.get("path"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        cmd.env("OIR_FILE", file);
    }
    if let Some(message) = payload
        .get("message")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        cmd.env("OIR_MESSAGE", message);
    }
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(windows)]
    cmd.creation_flags(0x0000_0200);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            return ShellResult {
                code: -1,
                stdout: String::new(),
                stderr: err.to_string(),
                timed_out: false,
            };
        }
    };
    let pid = child.id();
    let data = stdin_text.as_bytes().to_vec();
    let writer = child.stdin.take().map(|mut stdin| {
        tokio::spawn(async move {
            let _ = stdin.write_all(&data).await;
        })
    });
    let stdout_h = tokio::spawn(read_capped(child.stdout.take()));
    let stderr_h = tokio::spawn(read_capped(child.stderr.take()));
    let deadline = tokio::time::Instant::now() + Duration::from_millis(u64::from(spec.timeout_ms));
    let mut timed_out = false;
    let waited = tokio::select! {
        res = tokio::time::timeout_at(deadline, child.wait()) => {
            if let Ok(waited) = res {
                waited.ok()
            } else {
                timed_out = true;
                None
            }
        }
        () = ctx.cancel.cancelled() => {
            timed_out = true;
            None
        }
    };
    let status = if timed_out {
        kill_process_group(&mut child, pid).await;
        child.wait().await.ok()
    } else {
        waited
    };
    let stdout = stdout_h.await.unwrap_or_default();
    let stderr = stderr_h.await.unwrap_or_default();
    if let Some(writer) = writer {
        let _ = writer.await;
    }
    let code = status.and_then(|s| s.code()).unwrap_or(-1);
    ShellResult {
        code,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        timed_out,
    }
}

async fn read_capped<R: AsyncRead + Unpin + Send + 'static>(pipe: Option<R>) -> Vec<u8> {
    let mut out = Vec::new();
    let Some(mut pipe) = pipe else {
        return out;
    };
    let mut buf = [0u8; 8192];
    loop {
        match pipe.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => {
                if out.len() < MAX_HOOK_OUTPUT {
                    let take = (MAX_HOOK_OUTPUT - out.len()).min(n);
                    out.extend_from_slice(&buf[..take]);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    out
}

async fn kill_process_group(child: &mut Child, pid: Option<u32>) {
    #[cfg(unix)]
    {
        let mut killed = false;
        if let Some(pid) = pid {
            let target = format!("-{pid}");
            killed = ProcessCommand::new("kill")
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
        let mut killed = false;
        #[cfg(windows)]
        if let Some(pid) = pid {
            let mut kill = ProcessCommand::new("taskkill");
            kill.args(["/PID", &pid.to_string(), "/T", "/F"]);
            kill.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            killed = kill.status().await.is_ok_and(|status| status.success());
        }
        #[cfg(not(windows))]
        let _ = pid;
        if !killed {
            let _ = child.start_kill();
        }
    }
}

/// The first line of s, cut to at most max bytes on a UTF-8 boundary.
pub(crate) fn first_line(s: &str, max: usize) -> String {
    let line = s.split('\n').next().unwrap_or("");
    let mut end = line.len().min(max);
    while end > 0 && !line.is_char_boundary(end) {
        end -= 1;
    }
    line[..end].to_owned()
}

/// Keeps the first two-thirds and last third of an oversized string (oi
/// util.truncateMiddle).
pub(crate) fn truncate_middle(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_owned();
    }
    let mut head = max * 2 / 3;
    let tail = max - head;
    while head > 0 && !s.is_char_boundary(head) {
        head -= 1;
    }
    let mut start_tail = s.len() - tail;
    while start_tail < s.len() && !s.is_char_boundary(start_tail) {
        start_tail += 1;
    }
    format!(
        "{}\n\n[... {} bytes elided ...]\n\n{}",
        &s[..head],
        start_tail - head,
        &s[start_tail..]
    )
}
