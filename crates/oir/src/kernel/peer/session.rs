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
use super::session_report::{append_transcript, apply_settings, extract_report, normalize_usage};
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
        let conn = AcpConn::spawn(&template.command, &template.env, cwd)?;
        conn.initialize().await?;
        let (session_id, config_options) = conn.new_session(cwd, &[]).await?;
        apply_settings(&conn, &session_id, &template, &config_options).await?;
        Ok(PeerSession {
            conn,
            session_id,
            template,
            cwd: cwd.to_path_buf(),
            transcript_path,
            greeted: false,
        })
    }

    /// Session id assigned by the harness.
    #[must_use]
    pub fn session_id(&self) -> &str {
        &self.session_id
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

    /// Respawn a dead child and session/load the previous harness
    /// session, re-applying template settings afterwards. A load
    /// refusal is an error instructing the caller to start a new job.
    pub async fn respawn(&mut self) -> Result<(), String> {
        // The old child may still be alive (e.g. its reader died on a
        // protocol error while the process kept running): kill it
        // before spawning a replacement.
        self.conn.kill_child();
        let conn = AcpConn::spawn(&self.template.command, &self.template.env, &self.cwd)?;
        conn.initialize().await?;
        let loaded = conn
            .load_session(&self.session_id, &self.cwd, &[])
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
    pub async fn ensure_live(&mut self) -> Result<(), String> {
        if self.is_alive() {
            Ok(())
        } else {
            self.respawn().await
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
        if cancel.is_cancelled() {
            return Ok(cancelled_outcome(&self.transcript_path));
        }
        self.ensure_live().await?;
        if cancel.is_cancelled() {
            return Ok(cancelled_outcome(&self.transcript_path));
        }
        let mut texts = Vec::new();
        if !self.greeted && !self.template.prompt.trim().is_empty() {
            texts.push(self.template.prompt.clone());
        }
        texts.push(task.to_owned());
        let mut fut = Box::pin(self.conn.prompt(&self.session_id, &texts));
        let settled = tokio::select! {
            outcome = &mut fut => Some(outcome),
            () = cancel.cancelled() => None,
        };
        let (result, updates) = if let Some(outcome) = settled {
            match outcome {
                Ok(pair) => pair,
                // The child died because of a cancel that won the race:
                // still report cancelled, and make sure it is dead.
                Err(_) if cancel.is_cancelled() => {
                    self.conn.kill_child();
                    return Ok(cancelled_outcome(&self.transcript_path));
                }
                Err(e) => {
                    // Protocol errors (bad frame, killed reader) leave a
                    // possibly live child: make sure it is gone.
                    self.conn.kill_child();
                    return Err(e);
                }
            }
        } else {
            let grace = cancel_grace();
            let deadline = tokio::time::Instant::now() + grace;
            // A cancel write that times out may have left a half frame
            // on stdin (the write future was dropped before write_frame
            // could kill the child): force-kill instead of waiting.
            if tokio::time::timeout(grace, self.conn.cancel(&self.session_id))
                .await
                .is_err()
            {
                drop(fut);
                self.conn.kill_child();
                self.conn.drain_updates().await;
                return Ok(cancelled_outcome(&self.transcript_path));
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if let Ok(outcome) = tokio::time::timeout(remaining, &mut fut).await {
                match outcome {
                    Ok(pair) => pair,
                    // The harness closed the connection instead of
                    // answering after session/cancel: still cancelled.
                    Err(_) if cancel.is_cancelled() => {
                        // EOF is expected; a protocol error means the
                        // reader aborted, so the child may still run.
                        self.conn.kill_child();
                        return Ok(cancelled_outcome(&self.transcript_path));
                    }
                    Err(e) => {
                        self.conn.kill_child();
                        return Err(e);
                    }
                }
            } else {
                // Release the prompt future before touching the update
                // queue: a suspended prompt holds that queue's lock, so
                // draining with it alive would deadlock this task.
                drop(fut);
                self.conn.kill_child();
                self.conn.drain_updates().await;
                return Ok(cancelled_outcome(&self.transcript_path));
            }
        };
        append_transcript(&self.transcript_path, &updates);
        let report = extract_report(&updates);
        let mut stop_reason = result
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
            usage: normalize_usage(&result, &updates),
            stop_reason,
            transcript_path: self.transcript_path.clone(),
        })
    }
}

fn cancelled_outcome(path: &Path) -> PeerTurnOutcome {
    PeerTurnOutcome {
        status: "cancelled".to_owned(),
        report: String::new(),
        usage: normalize_usage(&json!({}), &[]),
        stop_reason: "cancelled".to_owned(),
        transcript_path: path.to_path_buf(),
    }
}
