//! ACP client over stdio JSON-RPC: spawn the harness command, route
//! responses by id, collect session/update notifications, answer
//! permission requests with allow, and send session/cancel.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot};

pub(super) type Pending = Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>>;
pub(super) type Updates = Arc<AsyncMutex<mpsc::Receiver<Value>>>;

/// Per-request timeout for handshake and config calls.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Bounded queues: notifications buffered between turns, and pending
/// replies queued for the writer task.
const UPDATE_QUEUE: usize = 1024;
const REPLY_QUEUE: usize = 64;

struct Inner {
    writer: Arc<AsyncMutex<ChildStdin>>,
    child: Arc<Mutex<Child>>,
    pending: Pending,
    updates: Updates,
    alive: Arc<AtomicBool>,
    next_id: Arc<AtomicI64>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        super::acp_live::kill_child_handle(&self.child);
        super::acp_live::unregister_child(&self.child);
    }
}

/// One spawned ACP harness process and its frame plumbing. Clones
/// share the connection; dropping the last clone kills the child.
#[derive(Clone)]
pub struct AcpConn {
    inner: Arc<Inner>,
}

impl AcpConn {
    /// Spawn `command` (argv, first element is the program) in `cwd`
    /// with `env` layered over the parent environment, and start the
    /// frame reader task.
    pub fn spawn(
        command: &[String],
        env: &BTreeMap<String, String>,
        cwd: &Path,
    ) -> Result<AcpConn, String> {
        let program = command
            .first()
            .ok_or_else(|| "peer command is empty".to_owned())?;
        let mut std_cmd = std::process::Command::new(program);
        std_cmd
            .args(&command[1..])
            .envs(env)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // Own process group so registry kill-all can take down any
        // grandchildren a harness wrapper spawns (e.g. bun run).
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            std_cmd.process_group(0);
        }
        let mut child = Command::from(std_cmd)
            .spawn()
            .map_err(|e| format!("spawn peer command {program:?}: {e}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "peer child stdin missing".to_owned())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "peer child stdout missing".to_owned())?;
        let writer = Arc::new(AsyncMutex::new(stdin));
        let child = Arc::new(Mutex::new(child));
        super::acp_live::register_child(&child);
        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let (tx, rx) = mpsc::channel::<Value>(UPDATE_QUEUE);
        let alive = Arc::new(AtomicBool::new(true));
        // Replies (permission answers / method errors) go through a
        // dedicated writer task so the reader never blocks on stdin.
        let (reply_tx, mut reply_rx) = mpsc::channel::<Value>(REPLY_QUEUE);
        let writer_task = Arc::clone(&writer);
        tokio::spawn(async move {
            while let Some(frame) = reply_rx.recv().await {
                if super::acp_reader::write_frame_locked(&writer_task, &frame)
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });
        let reader_pending = Arc::clone(&pending);
        let reader_alive = Arc::clone(&alive);
        tokio::spawn(async move {
            super::acp_reader::read_frames(stdout, reader_pending, reply_tx, tx, reader_alive)
                .await;
        });
        Ok(AcpConn {
            inner: Arc::new(Inner {
                writer,
                child,
                pending,
                updates: Arc::new(AsyncMutex::new(rx)),
                alive,
                next_id: Arc::new(AtomicI64::new(1)),
            }),
        })
    }

    /// True while the reader task has not hit EOF and the child runs.
    pub fn is_alive(&self) -> bool {
        if !self.inner.alive.load(Ordering::SeqCst) {
            return false;
        }
        match self.inner.child.lock() {
            Ok(mut child) => matches!(child.try_wait(), Ok(None)),
            Err(_) => false,
        }
    }

    /// Force-kill the child process (and its process group).
    pub fn kill_child(&self) {
        super::acp_live::kill_child_handle(&self.inner.child);
    }

    async fn write_frame(&self, frame: Value) -> Result<(), String> {
        super::acp_reader::write_frame_locked(&self.inner.writer, &frame).await
    }

    /// Send a JSON-RPC request and await its response (error frames
    /// surface as Err with the server message; handshake/config calls
    /// time out instead of hanging forever).
    pub async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.inner
            .pending
            .lock()
            .map_err(|_| "peer pending lock poisoned".to_owned())?
            .insert(id, tx);
        let _guard = super::acp_reader::PendingGuard::new(Arc::clone(&self.inner.pending), id);
        let frame = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let exchange = async {
            self.write_frame(frame).await?;
            match rx.await {
                Ok(result) => result,
                Err(_) => Err("peer connection closed awaiting response".to_owned()),
            }
        };
        match tokio::time::timeout(REQUEST_TIMEOUT, exchange).await {
            Ok(result) => result,
            Err(_) => Err(format!("peer request {method} timed out")),
        }
    }

    /// Send a JSON-RPC notification (no id, no response).
    pub async fn notify(&self, method: &str, params: Value) -> Result<(), String> {
        self.write_frame(json!({ "jsonrpc": "2.0", "method": method, "params": params }))
            .await
    }

    /// initialize handshake (protocolVersion 1).
    pub async fn initialize(&self) -> Result<Value, String> {
        self.request(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientInfo": { "name": "oir", "version": env!("CARGO_PKG_VERSION") },
                "clientCapabilities": {}
            }),
        )
        .await
    }

    /// session/new {cwd, mcpServers: []}; returns (sessionId, configOptions).
    pub async fn new_session(&self, cwd: &Path) -> Result<(String, Value), String> {
        let result = self
            .request(
                "session/new",
                json!({ "cwd": cwd.to_string_lossy(), "mcpServers": [] }),
            )
            .await?;
        let session_id = result
            .get("sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("session/new result missing sessionId: {result}"))?
            .to_owned();
        let config_options = result
            .get("configOptions")
            .cloned()
            .unwrap_or_else(|| json!([]));
        self.drain_updates().await;
        Ok((session_id, config_options))
    }

    /// session/load {sessionId, cwd}; Err when the harness refuses.
    pub async fn load_session(&self, session_id: &str, cwd: &Path) -> Result<Value, String> {
        let result = self
            .request(
                "session/load",
                json!({ "sessionId": session_id, "cwd": cwd.to_string_lossy(), "mcpServers": [] }),
            )
            .await?;
        // session/load replays history as notifications; drop them so
        // they cannot leak into the next prompt's report/usage.
        self.drain_updates().await;
        Ok(result)
    }

    /// session/cancel notification for the session's current turn.
    pub async fn cancel(&self, session_id: &str) -> Result<(), String> {
        self.notify("session/cancel", json!({ "sessionId": session_id }))
            .await
    }

    /// Discard queued notifications (between turns / after replay).
    pub async fn drain_updates(&self) {
        let mut guard = self.inner.updates.lock().await;
        while guard.try_recv().is_ok() {}
    }

    async fn collect_updates(&self, out: &mut Vec<Value>) {
        let mut guard = self.inner.updates.lock().await;
        while let Ok(update) = guard.try_recv() {
            out.push(update);
        }
    }

    /// session/prompt with text messages; returns (result, updates
    /// collected while the turn ran).
    pub async fn prompt(
        &self,
        session_id: &str,
        texts: &[String],
    ) -> Result<(Value, Vec<Value>), String> {
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, mut rx) = oneshot::channel();
        self.inner
            .pending
            .lock()
            .map_err(|_| "peer pending lock poisoned".to_owned())?
            .insert(id, tx);
        let _guard = super::acp_reader::PendingGuard::new(Arc::clone(&self.inner.pending), id);
        let prompt: Vec<Value> = texts
            .iter()
            .map(|t| json!({ "type": "text", "text": t }))
            .collect();
        let frame = json!({
            "jsonrpc": "2.0", "id": id, "method": "session/prompt",
            "params": { "sessionId": session_id, "prompt": prompt }
        });
        self.write_frame(frame).await?;
        let mut updates = Vec::new();
        let mut bytes = 0usize;
        loop {
            tokio::select! {
                resp = &mut rx => {
                    self.collect_updates(&mut updates).await;
                    let result = resp
                        .map_err(|_| "peer connection closed during prompt".to_owned())??;
                    return Ok((result, updates));
                }
                next = super::acp_reader::next_update(&self.inner.updates) => {
                    if let Some(update) = next {
                        super::acp_reader::push_update(&mut updates, &mut bytes, update);
                    } else {
                        // Reader hit EOF: a response that arrived just
                        // before it may still sit on rx.
                        self.collect_updates(&mut updates).await;
                        return match rx.try_recv() {
                            Ok(resp) => Ok((resp?, updates)),
                            Err(_) => Err("peer connection closed during prompt".to_owned()),
                        };
                    }
                }
            }
        }
    }
}
