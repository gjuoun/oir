//! Host session creation/resume (split from host_run.rs for the
//! 300-line gate): a new host session is tagged `host:<template>` so
//! later runs route back into host mode.

use crate::client::cli::ensure_session;
use crate::kernel::config::Config;
use crate::kernel::store::Store;

/// Creates or resumes the oir session of a host run: a new host session
/// is tagged `host:<template>` so later runs route back into host mode.
pub(crate) fn ensure_host_session(
    store: &mut Store,
    cfg: &Config,
    host: Option<&str>,
) -> Result<String, String> {
    let Some(name) = host else {
        return ensure_session(store, cfg);
    };
    let cwd_s = cfg.cwd.to_string_lossy().into_owned();
    let tag = format!("host:{name}");
    if let Some(id) = &cfg.session {
        if let Some(info) = store.get_session(id).map_err(|e| format!("{e:?}"))? {
            if info.agent != tag {
                return Err(format!(
                    "session {id} is not a host session for {name} (use --host {name} on a new session)"
                ));
            }
            return Ok(info.id);
        }
        return store
            .create_session(
                &cwd_s,
                crate::kernel::store::SessionOptions {
                    id: Some(id.clone()),
                    agent: tag.clone(),
                    ..Default::default()
                },
            )
            .map_err(|e| format!("{e:?}"));
    }
    if cfg.continue_last
        && let Some(info) = store
            .latest_session_for_cwd(&cwd_s)
            .map_err(|e| format!("{e:?}"))?
    {
        if info.agent != tag {
            return Err(format!(
                "latest session {} is not a host session for {name}",
                info.id
            ));
        }
        return Ok(info.id);
    }
    store
        .create_session(
            &cwd_s,
            crate::kernel::store::SessionOptions {
                agent: tag,
                ..Default::default()
            },
        )
        .map_err(|e| format!("{e:?}"))
}
