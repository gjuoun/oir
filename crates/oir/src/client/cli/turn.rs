//! Shared CLI turn helpers (session resolution, limits, model options).

use crate::kernel::agent;
use crate::kernel::config::Config;
use crate::kernel::store::{AppendOptions, SessionOptions, Store};
use crate::kernel::subagent;
use crate::kernel::types::kind;

#[cfg(test)]
pub(crate) use super::events::{ResultMeta, result_json_line, stream_event_line};

/// Map resolved config sub-agent keys into turn limits.
pub(crate) fn turn_limits(cfg: &Config) -> subagent::Limits {
    subagent::Limits::from_config(cfg)
}

/// Turn output limit from resolved config: max_tokens falls back to the
/// model's maxTokens (default 16384) when the global max_tokens is unset
/// (0). An explicit global max_tokens still wins. Turns have no step limit.
pub(crate) fn turn_max_tokens(cfg: &Config, caps: &crate::kernel::catalog::ModelCaps) -> u32 {
    if cfg.max_tokens != 0 {
        cfg.max_tokens
    } else {
        caps.max_tokens
    }
}

/// Resolve the target session:
/// - `--session <id>`: resume it, or create it with that id when absent;
/// - `-g/--global`: the one shared `global` session (`--new` resets it);
///   when the session's last cwd differs from the current cwd, append a
///   `cwd changed` user message and update the session cwd (idempotent);
/// - directory mode (default): `--new` creates a fresh session for this cwd;
///   otherwise reuse the newest session for this cwd, creating one if none.
pub(crate) fn ensure_session(store: &mut Store, cfg: &Config) -> Result<String, String> {
    let cwd_s = cfg.cwd.to_string_lossy().into_owned();
    if let Some(id) = &cfg.session {
        if let Some(info) = store.get_session(id).map_err(|e| format!("{e:?}"))? {
            return Ok(info.id);
        }
        return store
            .create_session(
                &cwd_s,
                SessionOptions {
                    id: Some(id.clone()),
                    ..Default::default()
                },
            )
            .map_err(|e| format!("{e:?}"));
    }
    if cfg.global_mode {
        if cfg.new_session {
            let info = store
                .reset_global_session(&cwd_s)
                .map_err(|e| format!("{e:?}"))?;
            return Ok(info.id);
        }
        let info = store.global_session(&cwd_s).map_err(|e| format!("{e:?}"))?;
        if info.cwd != cwd_s {
            let msg = format!(
                "cwd changed: {} → {cwd_s} (the current working directory is now {cwd_s})",
                info.cwd
            );
            let payload = agent::user_payload(&msg);
            store
                .append(&info.id, kind::USER, &payload, AppendOptions::default())
                .map_err(|e| format!("{e:?}"))?;
            store
                .set_session_cwd(&info.id, &cwd_s)
                .map_err(|e| format!("{e:?}"))?;
        }
        return Ok(info.id);
    }
    if cfg.new_session {
        return store
            .create_session(&cwd_s, SessionOptions::default())
            .map_err(|e| format!("{e:?}"));
    }
    if let Some(info) = store
        .latest_session_for_cwd(&cwd_s)
        .map_err(|e| format!("{e:?}"))?
    {
        return Ok(info.id);
    }
    store
        .create_session(&cwd_s, SessionOptions::default())
        .map_err(|e| format!("{e:?}"))
}
