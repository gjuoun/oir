//! Shared CLI turn helpers (session resolution, limits, model options).

use crate::kernel::config::Config;
use crate::kernel::store::{SessionOptions, Store};
use crate::kernel::subagent;

#[cfg(test)]
pub(crate) use super::events::{ResultMeta, result_json_line, stream_event_line};

/// Map resolved config sub-agent keys into turn limits.
pub(crate) fn turn_limits(cfg: &Config) -> subagent::Limits {
    subagent::Limits::from_config(cfg)
}

/// Turn limits from resolved config: max_steps as configured (config
/// default 200) and max_tokens falling back to the model's maxTokens
/// (default 16384) when the global max_tokens is unset (0). An explicit
/// global max_tokens still wins.
pub(crate) fn limit_params(cfg: &Config, caps: &crate::kernel::catalog::ModelCaps) -> (usize, u32) {
    let max_steps = usize::try_from(cfg.max_steps).unwrap_or(usize::MAX);
    let max_tokens = if cfg.max_tokens != 0 {
        cfg.max_tokens
    } else {
        caps.max_tokens
    };
    (max_steps, max_tokens)
}

/// Resolve the target session (answers Q3, oi semantics): a pinned
/// --session id must exist (else "no session <id>"); --continue picks
/// the newest session for this cwd, or creates one when none exist;
/// otherwise a fresh session is created.
pub(crate) fn ensure_session(store: &mut Store, cfg: &Config) -> Result<String, String> {
    let cwd_s = cfg.cwd.to_string_lossy().into_owned();
    if let Some(id) = &cfg.session {
        return match store.get_session(id).map_err(|e| format!("{e:?}"))? {
            Some(info) => Ok(info.id),
            None => Err(format!("no session {id}")),
        };
    }
    if cfg.continue_last
        && let Some(info) = store
            .list_sessions(1000)
            .map_err(|e| format!("{e:?}"))?
            .into_iter()
            .filter(|s| s.cwd == cwd_s)
            .max_by(|a, b| {
                a.created_ns
                    .cmp(&b.created_ns)
                    .then_with(|| a.id.cmp(&b.id))
            })
    {
        return Ok(info.id);
    }
    store
        .create_session(&cwd_s, SessionOptions::default())
        .map_err(|e| format!("{e:?}"))
}
