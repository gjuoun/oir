//! One persistent peer session: ACP connection plus harness session
//! id, template application (configOptions-driven), first-prompt
//! role injection, respawn + session/load continuation, transcript
//! appends, and per-turn report/usage extraction.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::acp::AcpConn;
use super::session_prompt::prompt_with_cancel;
use super::session_report::{
    append_transcript, apply_settings, cancelled_outcome, extract_report, normalize_usage,
};
use super::template::PeerTemplate;

/// Default wait for the harness to settle after session/cancel before
/// the child is killed (tests may shorten it via set_cancel_grace_ms).
static CANCEL_GRACE_MS: AtomicU64 = AtomicU64::new(10_000);

fn cancel_grace() -> Duration {
    Duration::from_millis(CANCEL_GRACE_MS.load(Ordering::Relaxed))
}

/// Test hook: shorten the cancel grace window.
#[cfg(test)]
pub(crate) fn set_cancel_grace_ms(ms: u64) {
    CANCEL_GRACE_MS.store(ms, Ordering::Relaxed);
}

/// Outcome of one peer turn (one session/prompt round).
#[derive(Debug, Clone, PartialEq)]
pub struct PeerTurnOutcome {
    /// completed | cancelled | error | <stopReason passthrough>
    pub status: String,
    /// Assistant text summary of the turn (agent_message_chunk concat).
    pub report: String,
    /// Normalized usage with external:true and the raw server usage.
    pub usage: Value,
    /// Server stopReason (empty when absent).
    pub stop_reason: String,
    /// Transcript JSONL path this turn appended to.
    pub transcript_path: PathBuf,
}

/// A live (or resumable) peer harness session.
pub struct PeerSession {
    conn: AcpConn,
    session_id: String,
    template: PeerTemplate,
    cwd: PathBuf,
    transcript_path: PathBuf,
    /// MCP servers handed to session/new and session/load (empty for peers;
    /// host mode passes the oir shim entry).
    mcp_servers: Vec<Value>,
    greeted: bool,
}

impl PeerSession {
    /// Spawn the harness, initialize, session/new, and apply the
    /// template's model/effort/mode.
    pub async fn start(
        template: PeerTemplate,
        cwd: &Path,
        transcript_path: PathBuf,
    ) -> Result<PeerSession, String> {
        Self::start_with(template, cwd, transcript_path, Vec::new()).await
    }

    /// Like [PeerSession::start], but registers `mcp_servers` with
    /// session/new (and re-registers them on session/load respawns).
    pub async fn start_with(
        template: PeerTemplate,
        cwd: &Path,
        transcript_path: PathBuf,
        mcp_servers: Vec<Value>,
    ) -> Result<PeerSession, String> {
        let stderr_path = super::transcript::stderr_path_for(&transcript_path);
        let conn = AcpConn::spawn(&template.command, &template.env, cwd, Some(&stderr_path))?;
        conn.initialize().await?;
        let (session_id, config_options) = conn.new_session(cwd, &mcp_servers).await?;
        apply_settings(&conn, &session_id, &template, &config_options).await?;
        Ok(PeerSession {
            conn,
            session_id,
            template,
            cwd: cwd.to_path_buf(),
            transcript_path,
            mcp_servers,
            greeted: false,
        })
    }

    /// Like [PeerSession::start_with], but resumes an existing harness
    /// session via session/load instead of session/new (host mode
    /// `--continue`). The template role prompt is not re-sent: the
    /// harness history already carries it.
    pub async fn resume_with(
        template: PeerTemplate,
        cwd: &Path,
        transcript_path: PathBuf,
        mcp_servers: Vec<Value>,
        session_id: &str,
    ) -> Result<PeerSession, String> {
        let stderr_path = super::transcript::stderr_path_for(&transcript_path);
        let conn = AcpConn::spawn(&template.command, &template.env, cwd, Some(&stderr_path))?;
        conn.initialize().await?;
        let loaded = conn
            .load_session(session_id, cwd, &mcp_servers)
            .await
            .map_err(|e| {
                format!(
                    "session {session_id} could not be resumed (session/load refused: {e});                      start a new session instead"
                )
            })?;
        let config_options = loaded
            .get("configOptions")
            .cloned()
            .unwrap_or_else(|| json!([]));
        apply_settings(&conn, session_id, &template, &config_options).await?;
        Ok(PeerSession {
            conn,
            session_id: session_id.to_owned(),
            template,
            cwd: cwd.to_path_buf(),
            transcript_path,
            mcp_servers,
            greeted: true,
        })
    }

    /// Session id assigned by the harness.
    #[must_use]
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Handle to this session's ACP connection (the steer mailbox).
    #[must_use]
    pub fn conn(&self) -> AcpConn {
        self.conn.clone()
    }

    /// Template this session was started from.
    #[must_use]
    pub fn template(&self) -> &PeerTemplate {
        &self.template
    }

    /// True while the underlying child process runs.
    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.conn.is_alive()
    }

    /// Force-kill the underlying child (daemon shutdown/tests).
    pub fn kill_child(&self) {
        self.conn.kill_child();
    }

    /// Force-kill the child and wait (bounded) for it to exit.
    pub async fn kill_child_wait(&self) {
        self.conn.kill_child_wait().await;
    }

    /// Respawn a dead child and session/load the previous harness
    /// session, re-applying template settings afterwards. A load
    /// refusal is an error instructing the caller to start a new job.
    /// A cancelled handshake returns Ok(()): the caller re-checks
    /// cancel and settles the turn as cancelled.
    pub async fn respawn(&mut self, cancel: &CancellationToken) -> Result<(), String> {
        tokio::select! {
            r = self.respawn_inner() => r,
            () = cancel.cancelled() => Ok(()),
        }
    }

    async fn respawn_inner(&mut self) -> Result<(), String> {
        // The old child may still be alive (e.g. its reader died on a
        // protocol error while the process kept running): kill it
        // before spawning a replacement.
        self.conn.kill_child_wait().await;
        let stderr_path = super::transcript::stderr_path_for(&self.transcript_path);
        let conn = AcpConn::spawn(
            &self.template.command,
            &self.template.env,
            &self.cwd,
            Some(&stderr_path),
        )?;
        conn.initialize().await?;
        let loaded = conn
            .load_session(&self.session_id, &self.cwd, &self.mcp_servers)
            .await
            .map_err(|e| {
                format!(
                    "peer session {} could not be resumed (session/load refused: {e}); \
                     start a new peer job instead",
                    self.session_id
                )
            })?;
        let config_options = loaded
            .get("configOptions")
            .cloned()
            .unwrap_or_else(|| json!([]));
        apply_settings(&conn, &self.session_id, &self.template, &config_options).await?;
        self.conn = conn;
        Ok(())
    }

    /// Respawn when the child has died; no-op while it lives.
    pub async fn ensure_live(&mut self, cancel: &CancellationToken) -> Result<(), String> {
        if self.is_alive() {
            Ok(())
        } else {
            self.respawn(cancel).await
        }
    }

    /// Send one task as a prompt turn. First turn sends
    /// [role prompt, task]; later turns send only the task.
    /// Cancelling `cancel` sends session/cancel and the turn
    /// settles as cancelled.
    pub async fn prompt_task(
        &mut self,
        task: &str,
        cancel: &CancellationToken,
    ) -> Result<PeerTurnOutcome, String> {
        self.prompt_task_stream(task, cancel, &mut |_update: &Value| {})
            .await
    }

    /// Like [PeerSession::prompt_task], forwarding every ACP update to
    /// `on_update` as it arrives (host mode renders the stream live).
    pub async fn prompt_task_stream(
        &mut self,
        task: &str,
        cancel: &CancellationToken,
        on_update: &mut (dyn FnMut(&Value) + Send),
    ) -> Result<PeerTurnOutcome, String> {
        if cancel.is_cancelled() {
            return Ok(cancelled_outcome(&self.transcript_path));
        }
        self.ensure_live(cancel).await?;
        if cancel.is_cancelled() {
            return Ok(cancelled_outcome(&self.transcript_path));
        }
        let mut texts = Vec::new();
        if !self.greeted && !self.template.prompt.trim().is_empty() {
            texts.push(self.template.prompt.clone());
        }
        texts.push(task.to_owned());
        let round = prompt_with_cancel(
            &self.conn,
            &self.session_id,
            &texts,
            cancel,
            cancel_grace(),
            on_update,
        )
        .await?;
        if round.cancelled {
            return Ok(cancelled_outcome(&self.transcript_path));
        }
        append_transcript(&self.transcript_path, &round.updates);
        let report = extract_report(&round.updates);
        let mut stop_reason = round
            .result
            .get("stopReason")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let status = if cancel.is_cancelled() || stop_reason == "cancelled" {
            stop_reason = "cancelled".to_owned();
            "cancelled".to_owned()
        } else if stop_reason.is_empty() || stop_reason == "end_turn" {
            "completed".to_owned()
        } else {
            stop_reason.clone()
        };
        if status != "error" && status != "cancelled" {
            self.greeted = true;
        }
        Ok(PeerTurnOutcome {
            status,
            report,
            usage: normalize_usage(&round.result, &round.updates),
            stop_reason,
            transcript_path: self.transcript_path.clone(),
        })
    }
}
