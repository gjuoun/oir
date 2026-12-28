//! A peer job's session: an ACP harness session or an `oir` session.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use super::acp::AcpConn;
use super::oir::{OirHost, OirPeerSession};
use super::session::{PeerSession, PeerTurnOutcome};

/// Host handle plus oir session id for steering an `oir` peer job.
#[derive(Clone)]
pub(super) struct OirHandle {
    pub(super) host: Arc<dyn OirHost>,
    pub(super) session_id: String,
}

/// Native steer handle for a running peer job.
#[derive(Clone)]
pub(super) enum SteerHandle {
    /// `type: oir`: daemon host + oir session id.
    Oir(OirHandle),
    /// `type: acp`: the connection whose active prompt round takes a
    /// second session/prompt as a steer.
    Acp(AcpConn),
}

/// One peer job's live session, dispatched by template kind.
pub(super) enum JobSession {
    Acp(PeerSession),
    Oir(OirPeerSession),
}

impl JobSession {
    pub(super) async fn prompt_task(
        &mut self,
        task: &str,
        cancel: &CancellationToken,
    ) -> Result<PeerTurnOutcome, String> {
        match self {
            JobSession::Acp(session) => session.prompt_task(task, cancel).await,
            JobSession::Oir(session) => session.prompt_task(task, cancel).await,
        }
    }

    pub(super) fn steer_handle(&self) -> SteerHandle {
        match self {
            JobSession::Acp(session) => SteerHandle::Acp(session.conn()),
            JobSession::Oir(session) => {
                let (host, session_id) = session.handle();
                SteerHandle::Oir(OirHandle { host, session_id })
            }
        }
    }

    pub(super) fn kill_child(&self) {
        if let JobSession::Acp(session) = self {
            session.kill_child();
        }
    }
}
