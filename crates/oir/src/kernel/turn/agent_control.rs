//! Steer/kill routing for sub-agent children (W-5): a child is either
//! queued in the parent turn's pending list, running (registered in the
//! shared registry when its turn starts), or finished.

use super::turn_subagent::PreparedAgent;
use super::*;

/// Register a child as running so steer/kill can reach it.
pub(super) fn register_running(prep: &PreparedAgent, cancel: &CancellationToken) {
    let mut reg = prep
        .registry
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reg.insert(
        prep.plan.child_id.clone(),
        RunningChild {
            cancel: cancel.clone(),
            steer: prep.steer_handle.clone(),
        },
    );
}

/// Remove a child from the running registry (its turn ended).
pub(super) fn unregister_running(prep: &PreparedAgent) {
    let mut reg = prep
        .registry
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reg.remove(&prep.plan.child_id);
}

fn append_steer_event(store: &mut Store, child_id: &str, text: &str) -> Result<(), String> {
    store
        .append(
            child_id,
            kind::STEER,
            &user_event_payload(text),
            AppendOptions::default(),
        )
        .map_err(|e| format!("store error: {e}"))?;
    Ok(())
}

fn check_child(store: &Store, parent_sid: &str, id: &str) -> Result<(), String> {
    let info = store
        .get_session(id)
        .map_err(|e| format!("store error: {e}"))?
        .ok_or_else(|| {
            subagent::SubagentError::UnknownChild {
                found: id.to_owned(),
            }
            .to_string()
        })?;
    if info.parent_session != parent_sid {
        return Err(subagent::SubagentError::NotAChild {
            found: id.to_owned(),
        }
        .to_string());
    }
    Ok(())
}

fn registry_get(setup: &TurnSetup, id: &str) -> Option<RunningChild> {
    let reg = setup
        .running
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reg.get(id).cloned()
}

/// Prompt-with-child steering: if the child is queued, the text lands
/// as a steer event on its session (delivered when they start); if it is
/// running, the text enters its live steer queue for the next step
/// boundary. Returns `Some(ack)` when steered; `None` when the child is
/// not active, so the caller continues it via the normal prompt path
/// (which validates that the child exists and belongs to this session).
pub(super) fn steer_if_active(
    store: &mut Store,
    setup: &TurnSetup,
    pending: &[PreparedAgent],
    id: &str,
    text: &str,
) -> Result<Option<String>, String> {
    if pending.iter().any(|p| p.plan.child_id == id) {
        append_steer_event(store, id, text)?;
        return Ok(Some(format!(
            "Steered queued agent {id}: instruction queued; the child will see it when it starts"
        )));
    }
    if let Some(handle) = registry_get(setup, id) {
        handle.steer.push(text.to_owned());
        return Ok(Some(format!(
            "Steered running agent {id}: instruction sent"
        )));
    }
    Ok(None)
}

/// Kill one child: queued children are dequeued and reported cancelled;
/// running children get their cancel token fired (their report status
/// becomes cancelled); an idle child is an idempotent no-op. Either
/// way the child can be prompted again afterwards.
pub(super) fn kill_agent(
    store: &mut Store,
    setup: &TurnSetup,
    parent_sid: &str,
    pending: &mut Vec<PreparedAgent>,
    id: &str,
) -> Result<String, String> {
    if let Some(pos) = pending.iter().position(|p| p.plan.child_id == id) {
        let prep = pending.remove(pos);
        let payload = subagent::report_payload(
            &prep.plan.child_id,
            &prep.plan.template.name,
            &prep.plan.request.description,
            "cancelled",
            "cancelled: agent was killed before it ran",
            "",
            "",
            &json!({"input_tokens": 0, "output_tokens": 0, "cache_read_tokens": 0, "cache_write_tokens": 0}),
        );
        store
            .append(
                parent_sid,
                subagent::KIND_REPORT,
                &payload,
                AppendOptions {
                    tainted: true,
                    ..Default::default()
                },
            )
            .map_err(|e| format!("store error: {e}"))?;
        return Ok(format!(
            "Killed queued agent {id} ({}); its report status is cancelled. Prompt it later with child {id} to continue it.",
            prep.plan.template.name
        ));
    }
    if let Some(handle) = registry_get(setup, id) {
        handle.cancel.cancel();
        return Ok(format!(
            "Kill sent to running agent {id}; its report status will be cancelled. Prompt it later with child {id} to continue it."
        ));
    }
    check_child(store, parent_sid, id)?;
    // Idempotent: the session stays alive and can be prompted again.
    Ok(format!(
        "Agent {id} is already idle (not running); nothing to kill. Prompt it with child {id} to continue it."
    ))
}
