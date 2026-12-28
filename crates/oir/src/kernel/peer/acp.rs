//! ACP client over stdio JSON-RPC: spawn the harness command, route
//! responses by id, collect session/update notifications, answer
//! permission requests with allow, and send session/cancel.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot};

pub(super) type Pending = Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>>;
pub(super) type Updates = Arc<AsyncMutex<mpsc::Receiver<(Value, usize)>>>;
/// Steer mailbox: Some while a prompt round is active on this connection.
pub(super) type SteerSlot = Arc<Mutex<Option<mpsc::UnboundedSender<String>>>>;

/// Per-request timeout for handshake and config calls.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Bounded queues: notifications buffered between turns, and pending
/// replies queued for the writer task.
const UPDATE_QUEUE: usize = 1024;
const REPLY_QUEUE: usize = 64;

pub(super) struct Inner {
    pub(super) writer: Arc<AsyncMutex<ChildStdin>>,
    pub(super) child: Arc<Mutex<Child>>,
    pub(super) pending: Pending,
    pub(super) updates: Updates,
    pub(super) alive: Arc<AtomicBool>,
    pub(super) next_id: Arc<AtomicI64>,
    pub(super) queued: Arc<AtomicUsize>,
    pub(super) steer: SteerSlot,
    pub(super) stderr_path: Option<PathBuf>,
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
    pub(super) inner: Arc<Inner>,
}

impl AcpConn {
    /// Spawn `command` (argv, first element is the program) in `cwd`
    /// with `env` layered over the parent environment, and start the
    /// frame reader task. When `stderr_path` is set, the child's
    /// stderr is appended there (private 0600) instead of discarded;
    /// request errors then carry its tail.
    pub fn spawn(
        command: &[String],
        env: &BTreeMap<String, String>,
        cwd: &Path,
        stderr_path: Option<&Path>,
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
            .stderr(
                match stderr_path.and_then(super::job::open_private_append) {
                    Some(file) => Stdio::from(file),
                    None => Stdio::null(),
                },
            );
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
        let Some(stdin) = child.stdin.take() else {
            if let Some(pid) = child.id() {
                super::acp_live::kill_process_group(pid);
            }
            let _ = child.start_kill();
            return Err("peer child stdin missing".to_owned());
        };
        let Some(stdout) = child.stdout.take() else {
            if let Some(pid) = child.id() {
                super::acp_live::kill_process_group(pid);
            }
            let _ = child.start_kill();
            return Err("peer child stdout missing".to_owned());
        };
        let writer = Arc::new(AsyncMutex::new(stdin));
        let child = Arc::new(Mutex::new(child));
        super::acp_live::register_child(&child);
        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let (tx, rx) = mpsc::channel::<(Value, usize)>(UPDATE_QUEUE);
        let queued = Arc::new(AtomicUsize::new(0));
        let alive = Arc::new(AtomicBool::new(true));
        // Replies (permission answers / method errors) go through a
        // dedicated writer task so the reader never blocks on stdin.
        let (reply_tx, mut reply_rx) = mpsc::channel::<Value>(REPLY_QUEUE);
        let writer_task = Arc::clone(&writer);
        let writer_pending = Arc::clone(&pending);
        let writer_alive = Arc::clone(&alive);
        tokio::spawn(async move {
            while let Some(frame) = reply_rx.recv().await {
                if let Err(e) = super::acp_reader::write_frame_locked(&writer_task, &frame).await {
                    writer_alive.store(false, Ordering::SeqCst);
                    if let Ok(mut map) = writer_pending.lock() {
                        for (_, sender) in map.drain() {
                            let _ = sender.send(Err(format!("peer write failed: {e}")));
                        }
                    }
                    break;
                }
            }
        });
        let reader_pending = Arc::clone(&pending);
        let reader_alive = Arc::clone(&alive);
        let reader_queued = Arc::clone(&queued);
        tokio::spawn(async move {
            super::acp_reader::read_frames(
                stdout,
                reader_pending,
                reply_tx,
                tx,
                reader_queued,
                reader_alive,
            )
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
                queued,
                steer: Arc::new(Mutex::new(None)),
                stderr_path: stderr_path.map(Path::to_path_buf),
            }),
        })
    }

    /// True while the reader task has not hit EOF and the child runs.
    pub fn is_alive(&self) -> bool {
        if !self.inner.alive.load(Ordering::SeqCst) {
            return false;
        }
        super::acp_live::child_running(&self.inner.child)
    }

    /// Hand `text` to the prompt round active on this connection as a
    /// steer (a second session/prompt on the same session). False when
    /// no round is active, so the caller can queue the text instead.
    pub fn steer(&self, text: String) -> bool {
        self.inner
            .steer
            .lock()
            .is_ok_and(|slot| slot.as_ref().is_some_and(|tx| tx.send(text).is_ok()))
    }

    /// Force-kill the child process (and its process group).
    pub fn kill_child(&self) {
        // Mark dead first so an immediate respawn check cannot trust a
        // child that has only just been signalled.
        self.inner.alive.store(false, Ordering::SeqCst);
        super::acp_live::kill_child_handle(&self.inner.child);
    }

    pub(super) async fn write_frame(&self, frame: Value) -> Result<(), String> {
        let result = super::acp_reader::write_frame_locked(&self.inner.writer, &frame).await;
        if result.is_err() {
            // A timed-out or failed write may leave a half frame on
            // stdin: kill the child so the next turn respawns cleanly.
            self.kill_child();
        }
        result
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
            Ok(result) => result.map_err(|e| {
                format!(
                    "{e}{}",
                    super::transcript::stderr_tail_note(self.inner.stderr_path.as_deref())
                )
            }),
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

    /// session/new {cwd, mcpServers}; returns (sessionId, configOptions).
    /// Peers pass `&[]`; host mode passes the oir MCP shim entry.
    pub async fn new_session(
        &self,
        cwd: &Path,
        mcp_servers: &[Value],
    ) -> Result<(String, Value), String> {
        let result = self
            .request(
                "session/new",
                json!({ "cwd": cwd.to_string_lossy(), "mcpServers": mcp_servers }),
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

    /// session/load {sessionId, cwd, mcpServers}; Err when the harness
    /// refuses. Host mode reloads with the same shim entry as session/new.
    pub async fn load_session(
        &self,
        session_id: &str,
        cwd: &Path,
        mcp_servers: &[Value],
    ) -> Result<Value, String> {
        let result = self
            .request(
                "session/load",
                json!({ "sessionId": session_id, "cwd": cwd.to_string_lossy(), "mcpServers": mcp_servers }),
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
}
