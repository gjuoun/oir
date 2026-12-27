//! `type: oir` peers: another oir session in the same daemon, driven
//! through a host hook the daemon installs on the parent turn.

use std::fmt;
use std::future::Future;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::session::PeerTurnOutcome;
use super::template::PeerTemplate;

/// One turn request for an `oir` peer session.
#[derive(Debug, Clone)]
pub struct OirTurnRequest {
    /// Parent session working directory (the peer session's cwd).
    pub cwd: PathBuf,
    /// Session to run on: an existing session to continue, or the id a
    /// new session is created with on the first turn.
    pub session_id: String,
    /// Template model override; None keeps the config default model.
    pub model: Option<String>,
    /// Template effort override.
    pub effort: Option<String>,
    /// Prompt text for this turn (role prompt + task on the first turn).
    pub prompt: String,
}

/// Outcome of one `oir` peer turn.
#[derive(Debug, Clone)]
pub struct OirTurnOutcome {
    /// Session the turn ran on.
    pub session_id: String,
    /// completed | cancelled | <stopReason passthrough>
    pub status: String,
    /// Raw stop reason (empty when absent).
    pub stop_reason: String,
    /// Final assistant text of the turn.
    pub report: String,
    /// Normalized usage with external:true.
    pub usage: Value,
    /// Transcript lines (JSON) appended to the job transcript.
    pub transcript: Vec<String>,
}

/// Future returned by [OirHost::run_turn].
pub type OirTurnFuture = Pin<Box<dyn Future<Output = Result<OirTurnOutcome, String>> + Send>>;

/// Host hook for `type: oir` peers: runs a normal session turn in the
/// same daemon (installed on the parent turn by the daemon).
pub trait OirHost: Send + Sync {
    /// Run one turn on `request.session_id`, creating the session when
    /// it does not exist yet. Cancelling `cancel` stops the turn.
    fn run_turn(&self, request: OirTurnRequest, cancel: CancellationToken) -> OirTurnFuture;
    /// Inject a steering message into a running session turn; true when
    /// the session was running and the text was queued into it.
    fn steer(&self, session_id: &str, text: &str) -> Result<bool, String>;
}

impl fmt::Debug for dyn OirHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OirHost")
    }
}

/// A `type: oir` peer job session: a normal oir session in this daemon.
pub struct OirPeerSession {
    host: Arc<dyn OirHost>,
    template: PeerTemplate,
    cwd: PathBuf,
    session_id: String,
    transcript_path: PathBuf,
    greeted: bool,
}

impl OirPeerSession {
    /// New session state bound to `session_id` (created on the first turn).
    #[must_use]
    pub fn new(
        host: Arc<dyn OirHost>,
        template: PeerTemplate,
        cwd: PathBuf,
        session_id: String,
        transcript_path: PathBuf,
    ) -> OirPeerSession {
        OirPeerSession {
            host,
            template,
            cwd,
            session_id,
            transcript_path,
            greeted: false,
        }
    }

    /// Host handle plus the oir session id (for steering this job).
    #[must_use]
    pub fn handle(&self) -> (Arc<dyn OirHost>, String) {
        (Arc::clone(&self.host), self.session_id.clone())
    }

    /// Send one task as a turn on the peer session. The first turn sends
    /// [role prompt, task]; later turns send only the task.
    pub async fn prompt_task(
        &mut self,
        task: &str,
        cancel: &CancellationToken,
    ) -> Result<PeerTurnOutcome, String> {
        if cancel.is_cancelled() {
            return Ok(PeerTurnOutcome {
                status: "cancelled".to_owned(),
                report: String::new(),
                usage: serde_json::json!({ "input_tokens": 0, "output_tokens": 0, "cache_read_tokens": 0, "cache_write_tokens": 0, "external": true }),
                stop_reason: "cancelled".to_owned(),
                transcript_path: self.transcript_path.clone(),
            });
        }
        let prompt = if self.greeted {
            task.to_owned()
        } else {
            first_prompt(&self.template.prompt, task)
        };
        let request = OirTurnRequest {
            cwd: self.cwd.clone(),
            session_id: self.session_id.clone(),
            model: self.template.model.clone(),
            effort: self.template.effort.clone(),
            prompt,
        };
        let mut outcome = self.host.run_turn(request, cancel.clone()).await?;
        if cancel.is_cancelled() && outcome.status != "cancelled" {
            // A host that returned "completed" after the cancel fired
            // still settles as cancelled (and must not mark greeted).
            outcome.status = "cancelled".to_owned();
            outcome.stop_reason = "cancelled".to_owned();
        }
        if outcome.status != "error" && outcome.status != "cancelled" {
            self.greeted = true;
        }
        self.session_id.clone_from(&outcome.session_id);
        append_lines(&self.transcript_path, &outcome.transcript);
        Ok(PeerTurnOutcome {
            status: outcome.status,
            report: outcome.report,
            usage: outcome.usage,
            stop_reason: outcome.stop_reason,
            transcript_path: self.transcript_path.clone(),
        })
    }
}

/// First prompt of a peer session: role prompt body then task.
fn first_prompt(role: &str, task: &str) -> String {
    let role = role.trim();
    if role.is_empty() {
        task.to_owned()
    } else {
        format!("{role}\n\n{task}")
    }
}

fn append_lines(path: &Path, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let Some(mut file) = super::job::open_private_append(path) else {
        return;
    };
    for line in lines {
        let _ = writeln!(file, "{line}");
    }
}
