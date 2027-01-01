//! Daemon client: sends one request line and renders response lines.

use std::collections::BTreeMap;
use std::path::Path;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::kernel::config::CliOverrides;

use super::paths::DaemonPaths;
use super::proto::{self, ErrorKind, Line, Request, RunOverrides, RunPrompt, VERSION};
use super::spawn;
use super::transport;

enum Attempt {
    Done,
    VersionMismatch,
}

/// Runs one request against the daemon (spawning it if needed). A
/// version mismatch restarts the daemon once and retries the request.
pub(crate) async fn run_request(
    paths: &DaemonPaths,
    cwd: &Path,
    overrides: &CliOverrides,
    prompt: &crate::client::cli::PromptParts,
    env: &BTreeMap<String, String>,
    prespawned: bool,
    on_line: &mut dyn FnMut(Line),
) -> Result<(), String> {
    let mut mismatch_seen = false;
    loop {
        match attempt_request(paths, cwd, overrides, prompt, env, prespawned, on_line).await? {
            Attempt::Done => return Ok(()),
            Attempt::VersionMismatch => {
                if mismatch_seen {
                    return Err("daemon version mismatch persisted after restart".to_owned());
                }
                mismatch_seen = true;
                wait_old_exit(paths).await;
                spawn::spawn_daemon(paths)?;
                let _ = spawn::wait_ready(&paths.socket).await?;
            }
        }
    }
}

async fn send_request<W: AsyncWriteExt + Unpin>(
    stream: &mut W,
    req: &Request,
) -> Result<(), String> {
    let encoded =
        proto::encode_request(req).map_err(|e| format!("failed to encode request: {e}"))?;
    stream.write_all(encoded.as_bytes()).await.map_err(lost)?;
    stream.write_all(b"\n").await.map_err(lost)?;
    stream.flush().await.map_err(lost)
}

/// Read the next non-empty response line.
async fn next_line<R: AsyncBufReadExt + Unpin>(
    reader: &mut R,
    buf: &mut String,
    closed: &str,
) -> Result<Line, String> {
    loop {
        buf.clear();
        let n = reader.read_line(buf).await.map_err(lost)?;
        if n == 0 {
            return Err(closed.to_owned());
        }
        let raw = buf.trim_end_matches(['\r', '\n']);
        if !raw.is_empty() {
            return proto::decode_line(raw).map_err(|e| format!("daemon sent invalid line: {e}"));
        }
    }
}

fn lost(err: impl std::fmt::Display) -> String {
    format!("daemon connection lost: {err}")
}

/// Sends the shutdown request and waits until the socket and pid file are
/// gone. Returns the stopped daemon's pid, or None when nothing was listening.
pub(crate) async fn shutdown(paths: &DaemonPaths) -> Result<Option<u32>, String> {
    let Ok(mut stream) = transport::connect(&paths.socket).await else {
        return Ok(None);
    };
    let pid = spawn::read_pid(paths);
    send_request(&mut stream, &Request::Shutdown).await?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let response = next_line(
        &mut reader,
        &mut line,
        "daemon closed the connection before the shutdown ack",
    )
    .await?;
    if !matches!(response, Line::Shutdown) {
        return Err(format!(
            "unexpected daemon response to shutdown: {response:?}"
        ));
    }
    spawn::wait_gone(paths).await?;
    Ok(pid)
}

async fn attempt_request(
    paths: &DaemonPaths,
    cwd: &Path,
    overrides: &CliOverrides,
    prompt: &crate::client::cli::PromptParts,
    env: &BTreeMap<String, String>,
    prespawned: bool,
    on_line: &mut dyn FnMut(Line),
) -> Result<Attempt, String> {
    let mut stream = if prespawned {
        spawn::wait_ready(&paths.socket).await?
    } else {
        spawn::connect_or_spawn(paths).await?
    };
    let request = Request::Run {
        version: VERSION.to_owned(),
        cwd: cwd.to_string_lossy().into_owned(),
        overrides: RunOverrides::from_cli(overrides),
        prompt: RunPrompt {
            prefix: prompt.prefix.clone(),
            base: prompt.base.clone(),
            image_count: 0,
        },
        env: env.clone(),
    };
    send_request(&mut stream, &request).await?;
    let mut reader = BufReader::new(stream);
    let mut buffer = String::new();
    let mut terminal = false;
    loop {
        let line = match next_line(
            &mut reader,
            &mut buffer,
            "daemon connection lost: stream closed before result",
        )
        .await
        {
            Ok(line) => line,
            Err(_) if terminal => return Ok(Attempt::Done),
            Err(e) => return Err(e),
        };
        if let Line::Error {
            kind: ErrorKind::VersionMismatch,
            ..
        } = &line
        {
            return Ok(Attempt::VersionMismatch);
        }
        if matches!(line, Line::Result { .. } | Line::Error { .. }) {
            terminal = true;
        }
        on_line(line);
    }
}

/// Sends one control request (list/show/steer/queue/stop) and reads its
/// single response line.
pub(crate) async fn control_request(
    paths: &DaemonPaths,
    request: &Request,
) -> Result<Line, String> {
    let mut stream = spawn::connect_or_spawn(paths).await?;
    send_request(&mut stream, request).await?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    next_line(
        &mut reader,
        &mut line,
        "daemon closed the connection before responding",
    )
    .await
}

/// Waits for the old daemon to exit, polling adaptively (200µs–5ms, 5 s cap).
async fn wait_old_exit(paths: &DaemonPaths) {
    let start = tokio::time::Instant::now();
    let mut poll = spawn::INITIAL_POLL_INTERVAL;
    while start.elapsed() < spawn::STOP_TIMEOUT {
        let socket_gone = transport::connect(&paths.socket).await.is_err();
        if socket_gone && !paths.pid.exists() {
            return;
        }
        tokio::time::sleep(poll).await;
        poll = spawn::next_poll(poll);
    }
}
