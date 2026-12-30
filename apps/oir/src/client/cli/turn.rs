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
/// - `-c/--continue`: reuse the newest session for this cwd, creating one
///   when there is none;
/// - otherwise (default, `--session` without an id): a fresh session.
pub(crate) fn ensure_session(store: &mut Store, cfg: &Config) -> Result<String, String> {
    let cwd_s = cfg.cwd.to_string_lossy().into_owned();
    if let Some(id) = &cfg.session {
        if let Some(info) = store.get_session(id).map_err(|e| format!("{e:?}"))? {
            return Ok(info.id);
        }
        let sid = store
            .create_session(
                &cwd_s,
                SessionOptions {
                    id: Some(id.clone()),
                    model: cfg.model.clone().unwrap_or_default(),
                    effort: cfg.effort.clone(),
                    ..Default::default()
                },
            )
            .map_err(|e| format!("{e:?}"))?;
        stamp_profile(store, &sid, cfg);
        return Ok(sid);
    }
    if cfg.continue_last
        && let Some(info) = store
            .latest_session_for_cwd(&cwd_s)
            .map_err(|e| format!("{e:?}"))?
    {
        return Ok(info.id);
    }
    let sid = store
        .create_session(
            &cwd_s,
            SessionOptions {
                model: cfg.model.clone().unwrap_or_default(),
                effort: cfg.effort.clone(),
                ..Default::default()
            },
        )
        .map_err(|e| format!("{e:?}"))?;
    stamp_profile(store, &sid, cfg);
    Ok(sid)
}

/// Records the launch profile on a freshly created root session
/// (OIR-191): resumed sessions keep the profile already on their row.
fn stamp_profile(store: &mut Store, sid: &str, cfg: &Config) {
    let _ = store.set_profile(sid, &cfg.profile);
}
