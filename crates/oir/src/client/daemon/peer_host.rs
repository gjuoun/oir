//! Daemon host for `type: oir` peers: runs another session turn in this
//! daemon (config resolved with the template's model/effort override,
//! a run lease taken on the peer session id).

use std::collections::BTreeMap;
use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::kernel::peer::{OirHost, OirTurnFuture, OirTurnRequest};

use super::shared::Shared;

/// OirHost installed on daemon turns: peer `oir` sessions run here.
pub(crate) struct DaemonOirHost {
    shared: Arc<Shared>,
    env: Arc<BTreeMap<String, String>>,
}

impl DaemonOirHost {
    pub(crate) fn new(shared: Arc<Shared>) -> DaemonOirHost {
        let env = Arc::clone(shared.process_env());
        DaemonOirHost { shared, env }
    }

    #[cfg(test)]
    pub(crate) fn with_env(shared: Arc<Shared>, env: BTreeMap<String, String>) -> DaemonOirHost {
        DaemonOirHost {
            shared,
            env: Arc::new(env),
        }
    }
}

impl OirHost for DaemonOirHost {
    fn run_turn(&self, request: OirTurnRequest, cancel: CancellationToken) -> OirTurnFuture {
        let shared = Arc::clone(&self.shared);
        let env = Arc::clone(&self.env);
        let (tx, rx) = tokio::sync::oneshot::channel();
        // The turn machinery is not Send (Rc tool state), so the peer
        // session turn runs on its own thread with a current-thread
        // runtime; only the outcome crosses back.
        let spawned = std::thread::Builder::new()
            .name("oir-peer-turn".to_owned())
            .spawn(move || {
                let result = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt.block_on(super::peer_turn::run_oir_turn(
                        &shared, &env, request, cancel,
                    )),
                    Err(e) => Err(format!("peer turn runtime: {e}")),
                };
                let _ = tx.send(result);
            });
        Box::pin(async move {
            if spawned.is_err() {
                return Err("failed to spawn the peer turn thread".to_owned());
            }
            rx.await
                .map_err(|_| "peer turn thread ended without a result".to_owned())?
        })
    }

    fn steer(&self, session_id: &str, text: &str) -> Result<bool, String> {
        // Only a running peer session takes a steer; the check and the
        // enqueue happen under one lock so an idle session can never
        // accumulate text the turn loop would not drain.
        Ok(self
            .shared
            .sessions
            .steer_if_running(session_id, text.to_owned()))
    }
}

#[cfg(test)]
#[path = "tests/peer_host.rs"]
mod tests;
