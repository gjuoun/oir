//! stdio transport: spawn the server process and speak newline-delimited
//! JSON-RPC over its stdin/stdout. No `tls` feature needed.

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex as TokioMutex;

use super::protocol::RequestError;
use super::rpc::{first_line, rpc_outcome};

/// Tail of stderr kept for error messages.
const STDERR_CAP: usize = 8192;

pub(super) struct StdioConn {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    stderr: Arc<TokioMutex<String>>,
    next_id: u64,
    /// Set once the pipe is unusable; later requests fail with this message.
    broken: Option<String>,
}

impl Drop for StdioConn {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

impl StdioConn {
    pub(super) fn spawn(
        command: &str,
        args: &[String],
        env: &[(String, String)],
        cwd: &Path,
    ) -> Result<Self, String> {
        let mut cmd = Command::new(command);
        cmd.args(args)
            .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd
            .spawn()
            .map_err(|err| format!("failed to start `{command}`: {err}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| format!("failed to start `{command}`: no stdin pipe"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| format!("failed to start `{command}`: no stdout pipe"))?;
        let stderr_pipe = child
            .stderr
            .take()
            .ok_or_else(|| format!("failed to start `{command}`: no stderr pipe"))?;
        let stderr = Arc::new(TokioMutex::new(String::new()));
        let sink = stderr.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr_pipe);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let mut guard = sink.lock().await;
                        guard.push_str(&line);
                        if guard.len() > STDERR_CAP {
                            let cut = guard.len() - STDERR_CAP;
                            guard.drain(..cut);
                        }
                    }
                }
            }
        });
        Ok(Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            stderr,
            next_id: 1,
            broken: None,
        })
    }

    /// Exit status / stderr tail for error messages.
    async fn exit_note(&mut self) -> String {
        // The child may be mid-exit when its stdout closes; poll briefly
        // so the note can name the exit status instead of guessing.
        let mut status = None;
        for _ in 0..20 {
            match self.child.try_wait() {
                Ok(Some(exited)) => {
                    status = Some(format!("child exited ({exited})"));
                    break;
                }
                Ok(None) => tokio::time::sleep(Duration::from_millis(5)).await,
                Err(err) => {
                    status = Some(format!("child status unknown ({err})"));
                    break;
                }
            }
        }
        let status = status.unwrap_or_else(|| "child still running".to_owned());
        // Give the stderr reader a moment to drain the final lines.
        tokio::time::sleep(Duration::from_millis(10)).await;
        let stderr = self.stderr.lock().await.clone();
        let tail: String = stderr
            .trim()
            .chars()
            .rev()
            .take(300)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<String>()
            .replace('\n', " | ");
        if tail.is_empty() {
            status
        } else {
            format!("{status}; stderr: {tail}")
        }
    }

    async fn write_msg(&mut self, body: &Value) -> Result<(), RequestError> {
        if let Some(broken) = &self.broken {
            return Err(RequestError::Transport(broken.clone()));
        }
        let mut line = body.to_string();
        line.push('\n');
        let result = async {
            self.stdin.write_all(line.as_bytes()).await?;
            self.stdin.flush().await
        }
        .await;
        match result {
            Ok(()) => Ok(()),
            Err(err) => {
                let note = self.exit_note().await;
                let message = format!("failed to write to stdio server: {err}; {note}");
                self.broken = Some(message.clone());
                Err(RequestError::Transport(message))
            }
        }
    }

    pub(super) async fn notify(&mut self, method: &str) -> Result<(), RequestError> {
        let body = json!({"jsonrpc": "2.0", "method": method});
        self.write_msg(&body).await
    }

    pub(super) async fn request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RequestError> {
        if let Some(broken) = &self.broken {
            return Err(RequestError::Transport(broken.clone()));
        }
        let id = self.next_id;
        self.next_id += 1;
        let body = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        self.write_msg(&body).await?;
        if let Ok(result) = tokio::time::timeout(timeout, self.read_response(id, method)).await {
            result
        } else {
            let message = format!(
                "timed out after {}s waiting for {method} response (id {id}) from stdio server",
                timeout.as_secs()
            );
            self.broken = Some(message.clone());
            Err(RequestError::Transport(message))
        }
    }

    async fn read_response(&mut self, id: u64, method: &str) -> Result<Value, RequestError> {
        loop {
            let mut line = String::new();
            let n = match self.stdout.read_line(&mut line).await {
                Ok(n) => n,
                Err(err) => {
                    let note = self.exit_note().await;
                    let message = format!(
                        "failed reading stdio server stdout while waiting for {method} (id {id}): {err}; {note}"
                    );
                    self.broken = Some(message.clone());
                    return Err(RequestError::Transport(message));
                }
            };
            if n == 0 {
                let note = self.exit_note().await;
                let message = format!(
                    "stdio server closed stdout while waiting for {method} (id {id}): {note}"
                );
                self.broken = Some(message.clone());
                return Err(RequestError::Transport(message));
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            match serde_json::from_str::<Value>(trimmed) {
                Ok(value) => {
                    if value.get("id").and_then(Value::as_u64) == Some(id) {
                        return rpc_outcome(&value);
                    }
                    // Notifications / unrelated messages: keep waiting.
                }
                Err(err) => {
                    let note = self.exit_note().await;
                    let message = format!(
                        "invalid JSON from stdio server while waiting for {method} (id {id}): {err}: {}; {note}",
                        first_line(trimmed)
                    );
                    self.broken = Some(message.clone());
                    return Err(RequestError::Transport(message));
                }
            }
        }
    }
}
