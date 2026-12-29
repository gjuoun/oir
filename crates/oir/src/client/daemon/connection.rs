//! Per-connection request dispatch for the daemon server.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, ReadHalf,
    WriteHalf, split,
};
use tokio::sync::Notify;

use crate::client::cli::PromptParts;

use crate::kernel::config::CliOverrides;

use super::proto::{self, ErrorKind, Line, Request, VERSION};
use super::server::append_log;
use super::session_control::handle_control;
use super::session_run::run_session;
use super::shared::Shared;

/// Resolves when the client closes its side of the socket.
async fn wait_disconnect<S: AsyncRead + Unpin>(reader: &mut BufReader<ReadHalf<S>>) {
    let mut buf = [0u8; 64];
    while matches!(reader.read(&mut buf).await, Ok(n) if n > 0) {}
}

async fn send_encoded<S: AsyncWrite + Unpin>(
    writer: &mut WriteHalf<S>,
    encoded: &str,
) -> std::io::Result<()> {
    writer.write_all(encoded.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await
}

async fn send_line<S: AsyncWrite + Unpin>(
    writer: &mut WriteHalf<S>,
    line: &Line,
) -> std::io::Result<()> {
    let encoded = proto::encode_line(line).map_err(std::io::Error::other)?;
    send_encoded(writer, &encoded).await
}

/// Minimal per-connection outbound line queue. Replaces an unbounded mpsc
/// channel whose 32-slot block sized by the large Line enum cost several
/// KiB per concurrent session (OIR-130d).
#[derive(Default)]
struct LineQueue {
    lines: Mutex<VecDeque<String>>,
    alive: AtomicBool,
    notify: Notify,
}

impl LineQueue {
    fn new() -> Arc<Self> {
        Arc::new(LineQueue {
            lines: Mutex::new(VecDeque::new()),
            alive: AtomicBool::new(true),
            notify: Notify::new(),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<String>> {
        self.lines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn push(&self, line: String) {
        if !self.alive.load(Ordering::Acquire) {
            return;
        }
        self.lock().push_back(line);
        self.notify.notify_one();
    }

    fn close(&self) {
        self.alive.store(false, Ordering::Release);
        self.notify.notify_one();
    }

    async fn pop(&self) -> Option<String> {
        loop {
            {
                let mut lines = self.lock();
                if let Some(line) = lines.pop_front() {
                    return Some(line);
                }
                if !self.alive.load(Ordering::Acquire) {
                    return None;
                }
            }
            self.notify.notified().await;
        }
    }
}

/// Control requests carry no cwd/env: the per-config-dir daemon resolves the
/// store from its own process environment and working directory.
fn control_line(request: &Request, shared: &Arc<Shared>) -> Line {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
    match shared.config(&cwd, &CliOverrides::default(), &env) {
        Ok(cfg) => handle_control(request, &cfg, shared),
        Err(e) => Line::Error {
            kind: ErrorKind::Config,
            message: e.to_string(),
        },
    }
}

/// Handles one client connection: a run request streams session lines, a
/// shutdown request flushes every store, acks, and wakes the daemon loop.
pub(crate) async fn handle_connection<S>(
    stream: S,
    shutdown: Rc<Notify>,
    log_path: PathBuf,
    shared: Arc<Shared>,
) where
    S: AsyncRead + AsyncWrite + Unpin + 'static,
{
    let (read_half, mut write_half) = split(stream);
    // Small buffer (OIR-73, C-4): the request line is read once; a 1 KiB
    // BufReader per concurrent session costs measurable peak RSS, and the
    // line is read from the socket either way.
    let mut reader = BufReader::with_capacity(64, read_half);
    let mut line = String::new();
    match reader.read_line(&mut line).await {
        Ok(0) | Err(_) => return,
        Ok(_) => {}
    }
    let request = match proto::decode_request(line.trim_end()) {
        Ok(request) => request,
        Err(e) => {
            let _ = send_line(
                &mut write_half,
                &Line::Error {
                    kind: ErrorKind::Config,
                    message: format!("invalid request: {e}"),
                },
            )
            .await;
            return;
        }
    };
    drop(line);
    let Request::Run {
        version,
        cwd,
        overrides,
        prompt,
        env,
    } = request
    else {
        match request {
            Request::Shutdown => {
                shared.flush_stores();
                let _ = send_line(&mut write_half, &Line::Shutdown).await;
                shutdown.notify_one();
            }
            control => {
                let response = control_line(&control, &shared);
                let _ = send_line(&mut write_half, &response).await;
            }
        }
        return;
    };
    if version != VERSION {
        let message = format!("daemon version {VERSION} does not match client version {version}");
        append_log(&log_path, &format!("version mismatch: {message}"));
        let _ = send_line(
            &mut write_half,
            &Line::Error {
                kind: ErrorKind::VersionMismatch,
                message,
            },
        )
        .await;
        shutdown.notify_one();
        return;
    }
    let cfg = match shared.config(Path::new(&cwd), &overrides.to_cli(), &env) {
        Ok(cfg) => cfg,
        Err(e) => {
            let _ = send_line(
                &mut write_half,
                &Line::Error {
                    kind: ErrorKind::Config,
                    message: e.to_string(),
                },
            )
            .await;
            return;
        }
    };
    drop(env);
    drop(version);
    drop(cwd);
    drop(overrides);
    drop(shutdown);
    let prompt = PromptParts {
        prefix: prompt.prefix,
        base: prompt.base,
    };
    let queue = LineQueue::new();
    let writer = {
        let queue = Arc::clone(&queue);
        let fut = async move {
            while let Some(encoded) = queue.pop().await {
                if send_encoded(&mut write_half, &encoded).await.is_err() {
                    break;
                }
            }
            queue.alive.store(false, Ordering::Release);
        };
        tokio::task::spawn_local(fut)
    };
    // Run the session in its own local task so the connection future stays
    // tiny while the turn awaits the model (OIR-130d).
    let sid_slot: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let shared_conn = Arc::clone(&shared);
    let session_task = {
        let queue = Arc::clone(&queue);
        let mut emit = move |line: Line| {
            if queue.alive.load(Ordering::Acquire)
                && let Ok(encoded) = proto::encode_line(&line)
            {
                queue.push(encoded);
            }
        };
        let sid_slot_task = Arc::clone(&sid_slot);
        let fut = async move {
            run_session(&cfg, &shared, &prompt, &mut emit, &sid_slot_task).await;
        };
        tokio::task::spawn_local(fut)
    };
    tokio::pin!(session_task);
    let mut completed = false;
    {
        let closed = wait_disconnect(&mut reader);
        tokio::pin!(closed);
        tokio::select! {
            _ = &mut session_task => completed = true,
            () = &mut closed => {
                append_log(&log_path, "client disconnected; session aborted");
                let sid = sid_slot.lock().ok().and_then(|s| s.clone());
                if let Some(sid) = &sid {
                    shared_conn.sessions.mark_stopped(sid);
                    crate::kernel::jobs::kill_owned_silent(
                        sid,
                        crate::kernel::jobs::JobOutcome::Killed,
                    );
                }
                session_task.abort();
            }
        }
    }
    if !completed {
        let _ = session_task.await;
        // B6: the runner is gone (task aborted above, lease dropped
        // by the await). This Run session was marked stopped above, so
        // the watchdog refuses to wake it; the nudge only serves other
        // owners with a pending wake (no self-sustaining loop).
        if !crate::kernel::jobs::pending_wake_owners().is_empty() {
            crate::kernel::jobs::notify_completion();
        }
    }
    queue.close();
    let _ = writer.await;
}
