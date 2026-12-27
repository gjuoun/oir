//! A peer job's session: an ACP harness session or an `oir` session.

use std::sync::{Arc, Mutex};

use tokio_util::sync::CancellationToken;

use super::oir::{OirHost, OirPeerSession};
use super::session::{PeerSession, PeerTurnOutcome};

/// Host handle plus oir session id for steering an `oir` peer job.
#[derive(Clone)]
pub(super) struct OirHandle {
    pub(super) host: Arc<dyn OirHost>,
    pub(super) session_id: String,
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

    pub(super) fn child_handle(&self) -> Option<Arc<Mutex<tokio::process::Child>>> {
        match self {
            JobSession::Acp(session) => Some(session.tokio_child_handle()),
            JobSession::Oir(_) => None,
        }
    }

    pub(super) fn oir_handle(&self) -> Option<OirHandle> {
        match self {
            JobSession::Acp(_) => None,
            JobSession::Oir(session) => {
                let (host, session_id) = session.handle();
                Some(OirHandle { host, session_id })
            }
        }
    }

    pub(super) fn kill_child(&self) {
        if let JobSession::Acp(session) = self {
            session.kill_child();
        }
    }
}
