//! One persistent peer session: ACP connection plus harness session
//! id, template application (configOptions-driven), first-prompt
//! role injection, respawn + session/load continuation, transcript
//! appends, and per-turn report/usage extraction.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::acp::AcpConn;
use super::template::PeerTemplate;

/// How long a cancelled turn waits for the harness to settle after
/// session/cancel before the child is killed.
const CANCEL_GRACE: Duration = Duration::from_secs(10);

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
        let (session_id, config_options) = conn.new_session(cwd).await?;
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
        let conn = AcpConn::spawn(&self.template.command, &self.template.env, &self.cwd)?;
        conn.initialize().await?;
        let loaded = conn
            .load_session(&self.session_id, &self.cwd)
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
        self.ensure_live().await?;
        let mut texts = Vec::new();
        if !self.greeted && !self.template.prompt.trim().is_empty() {
            texts.push(self.template.prompt.clone());
        }
        texts.push(task.to_owned());
        let fut = self.conn.prompt(&self.session_id, &texts);
        tokio::pin!(fut);
        let settled = tokio::select! {
            outcome = &mut fut => Some(outcome),
            () = cancel.cancelled() => None,
        };
        let (result, updates) = if let Some(outcome) = settled {
            let pair = outcome?;
            self.greeted = true;
            pair
        } else {
            let _ = self.conn.cancel(&self.session_id).await;
            if let Ok(outcome) = tokio::time::timeout(CANCEL_GRACE, &mut fut).await {
                let pair = outcome?;
                self.greeted = true;
                pair
            } else {
                // Harness ignored session/cancel: kill it and settle
                // the turn as cancelled so the slot frees.
                self.conn.kill_child();
                self.conn.drain_updates().await;
                return Ok(PeerTurnOutcome {
                    status: "cancelled".to_owned(),
                    report: String::new(),
                    usage: normalize_usage(&json!({}), &[]),
                    stop_reason: "cancelled".to_owned(),
                    transcript_path: self.transcript_path.clone(),
                });
            }
        };
        append_transcript(&self.transcript_path, &updates);
        let report = extract_report(&updates);
        let stop_reason = result
            .get("stopReason")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let status = if cancel.is_cancelled() || stop_reason == "cancelled" {
            "cancelled".to_owned()
        } else if stop_reason.is_empty() || stop_reason == "end_turn" {
            "completed".to_owned()
        } else {
            stop_reason.clone()
        };
        Ok(PeerTurnOutcome {
            status,
            report,
            usage: normalize_usage(&result, &updates),
            stop_reason,
            transcript_path: self.transcript_path.clone(),
        })
    }
}

/// Apply template model/effort/mode per the harness's advertised
/// configOptions: present configIds go through set_config_option;
/// a model without a model configId goes through set_model (agy);
/// absent effort/mode configIds are not invented.
async fn apply_settings(
    conn: &AcpConn,
    session_id: &str,
    template: &PeerTemplate,
    config_options: &Value,
) -> Result<(), String> {
    let present = |config_id: &str| {
        config_options.as_array().is_some_and(|opts| {
            opts.iter()
                .any(|o| o.get("configId").and_then(Value::as_str) == Some(config_id))
        })
    };
    for (config_id, value) in [
        ("model", &template.model),
        ("effort", &template.effort),
        ("mode", &template.mode),
    ] {
        let Some(value) = value else { continue };
        if present(config_id) {
            conn.request(
                "session/set_config_option",
                json!({ "sessionId": session_id, "configId": config_id, "value": value }),
            )
            .await?;
        } else if config_id == "model" {
            conn.request(
                "session/set_model",
                json!({ "sessionId": session_id, "modelId": value }),
            )
            .await?;
        }
    }
    Ok(())
}

fn append_transcript(path: &Path, updates: &[Value]) {
    if updates.is_empty() {
        return;
    }
    let Some(mut file) = super::job::open_private_append(path) else {
        return;
    };
    for update in updates {
        if let Ok(line) = serde_json::to_string(update) {
            let _ = writeln!(file, "{line}");
        }
    }
}

fn extract_report(updates: &[Value]) -> String {
    let mut report = String::new();
    for frame in updates {
        let update = &frame["params"]["update"];
        if update.get("sessionUpdate").and_then(Value::as_str) == Some("agent_message_chunk")
            && let Some(text) = update["content"]["text"].as_str()
        {
            report.push_str(text);
        }
    }
    report
}

fn usage_field(usage: &Value, keys: &[&str]) -> i64 {
    keys.iter()
        .find_map(|k| usage.get(k).and_then(Value::as_i64))
        .map_or(0, |v| v.max(0))
}

/// Normalize server usage (result.usage, else the last usage_update)
/// into the external ledger shape carried in peer payloads.
fn normalize_usage(result: &Value, updates: &[Value]) -> Value {
    let from_update = updates.iter().rev().find_map(|frame| {
        let update = &frame["params"]["update"];
        (update.get("sessionUpdate").and_then(Value::as_str) == Some("usage_update"))
            .then(|| update.get("usage").cloned())
            .flatten()
    });
    let raw = result
        .get("usage")
        .cloned()
        .or(from_update)
        .unwrap_or_else(|| json!({}));
    json!({
        "input_tokens": usage_field(&raw, &["inputTokens", "input_tokens", "promptTokens", "prompt_tokens"]),
        "output_tokens": usage_field(&raw, &["outputTokens", "output_tokens", "completionTokens", "completion_tokens"]),
        "cache_read_tokens": usage_field(&raw, &["cacheReadTokens", "cache_read_tokens", "cacheReadInputTokens"]),
        "cache_write_tokens": usage_field(&raw, &["cacheWriteTokens", "cache_write_tokens", "cacheCreationInputTokens"]),
        "external": true,
        "raw": raw,
    })
}
