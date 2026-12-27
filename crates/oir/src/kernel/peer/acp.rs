//! ACP client over stdio JSON-RPC: spawn the harness command, route
//! responses by id, collect session/update notifications, answer
//! permission requests with allow, and send session/cancel.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot};

pub(super) type Pending = Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>>;
type Updates = Arc<AsyncMutex<mpsc::UnboundedReceiver<Value>>>;

/// One spawned ACP harness process and its frame plumbing.
#[derive(Clone)]
pub struct AcpConn {
    writer: Arc<AsyncMutex<ChildStdin>>,
    child: Arc<Mutex<Child>>,
    pending: Pending,
    updates: Updates,
    alive: Arc<AtomicBool>,
    next_id: Arc<AtomicI64>,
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
        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let (tx, rx) = mpsc::unbounded_channel::<Value>();
        let alive = Arc::new(AtomicBool::new(true));
        let reader_pending = Arc::clone(&pending);
        let reader_writer = Arc::clone(&writer);
        let reader_alive = Arc::clone(&alive);
        tokio::spawn(async move {
            super::acp_reader::read_frames(stdout, reader_pending, reader_writer, tx, reader_alive)
                .await;
        });
        Ok(AcpConn {
            writer,
            child: Arc::new(Mutex::new(child)),
            pending,
            updates: Arc::new(AsyncMutex::new(rx)),
            alive,
            next_id: Arc::new(AtomicI64::new(1)),
        })
    }

    /// True while the reader task has not hit EOF and the child runs.
    pub fn is_alive(&self) -> bool {
        if !self.alive.load(Ordering::SeqCst) {
            return false;
        }
        match self.child.lock() {
            Ok(mut child) => matches!(child.try_wait(), Ok(None)),
            Err(_) => false,
        }
    }

    /// Child handle for registry-level kill (daemon shutdown).
    pub fn child_handle(&self) -> Arc<Mutex<Child>> {
        Arc::clone(&self.child)
    }

    /// Force-kill the child process.
    pub fn kill_child(&self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.start_kill();
        }
    }

    async fn write_frame(&self, frame: Value) -> Result<(), String> {
        let mut line =
            serde_json::to_string(&frame).map_err(|e| format!("encode ACP frame: {e}"))?;
        line.push('\n');
        let mut stdin = self.writer.lock().await;
        stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("write ACP frame: {e}"))?;
        stdin
            .flush()
            .await
            .map_err(|e| format!("flush ACP frame: {e}"))
    }

    /// Send a JSON-RPC request and await its response (error frames
    /// surface as Err with the server message).
    pub async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .map_err(|_| "peer pending lock poisoned".to_owned())?
            .insert(id, tx);
        if let Err(e) = self
            .write_frame(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await
        {
            self.pending
                .lock()
                .map_err(|_| "peer pending lock poisoned".to_owned())?
                .remove(&id);
            return Err(e);
        }
        match rx.await {
            Ok(result) => result,
            Err(_) => Err("peer connection closed awaiting response".to_owned()),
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
        Ok((session_id, config_options))
    }

    /// session/load {sessionId, cwd}; Err when the harness refuses.
    pub async fn load_session(&self, session_id: &str, cwd: &Path) -> Result<Value, String> {
        self.request(
            "session/load",
            json!({ "sessionId": session_id, "cwd": cwd.to_string_lossy(), "mcpServers": [] }),
        )
        .await
    }

    /// session/cancel notification for the session's current turn.
    pub async fn cancel(&self, session_id: &str) -> Result<(), String> {
        self.notify("session/cancel", json!({ "sessionId": session_id }))
            .await
    }

    /// session/prompt with text messages; returns (result, updates
    /// collected while the turn ran).
    pub async fn prompt(
        &self,
        session_id: &str,
        texts: &[String],
    ) -> Result<(Value, Vec<Value>), String> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .map_err(|_| "peer pending lock poisoned".to_owned())?
            .insert(id, tx);
        let prompt: Vec<Value> = texts
            .iter()
            .map(|t| json!({ "type": "text", "text": t }))
            .collect();
        let frame = json!({
            "jsonrpc": "2.0", "id": id, "method": "session/prompt",
            "params": { "sessionId": session_id, "prompt": prompt }
        });
        if let Err(e) = self.write_frame(frame).await {
            self.pending
                .lock()
                .map_err(|_| "peer pending lock poisoned".to_owned())?
                .remove(&id);
            return Err(e);
        }
        let mut updates = Vec::new();
        let mut rx = rx;
        loop {
            tokio::select! {
                resp = &mut rx => {
                    let mut guard = self.updates.lock().await;
                    while let Ok(update) = guard.try_recv() {
                        updates.push(update);
                    }
                    return Ok((resp.map_err(|_| "peer connection closed during prompt".to_owned())??, updates));
                }
                next = next_update(&self.updates) => {
                    match next {
                        Some(update) => updates.push(update),
                        None => {
                            return Err("peer connection closed during prompt".to_owned());
                        }
                    }
                }
            }
        }
    }
}

async fn next_update(updates: &Updates) -> Option<Value> {
    let mut guard = updates.lock().await;
    guard.recv().await
}
