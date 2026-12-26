//! Local session store helpers for the CLI (new/continue id resolution).

use std::path::Path;

use crate::kernel::config::Config;
use crate::kernel::store::{SessionInfo, SessionOptions, Store};

use super::args::Cli;
use super::prompt::{PromptParts, assemble_prompt_parts, read_prompt_file};

pub(super) fn prompt_parts(
    cli: &Cli,
    override_text: Option<String>,
) -> Result<Option<PromptParts>, String> {
    if let Some(text) = override_text {
        let base = if text == "-" {
            read_prompt_file(Path::new("-"))?
        } else {
            text
        };
        return Ok(Some(PromptParts {
            prefix: String::new(),
            base,
        }));
    }
    if cli.prompt.is_none() && cli.prompt_file.is_none() {
        return Ok(None);
    }
    assemble_prompt_parts(cli).map(Some)
}

pub(super) fn open_local_store(cfg: &Config) -> Result<Store, String> {
    if let Some(parent) = cfg.db.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create db directory {}: {e}", parent.display()))?;
    }
    Store::open(&cfg.db).map_err(|e| format!("failed to open db {}: {e:?}", cfg.db.display()))
}

pub(super) fn session_lookup(cfg: &Config, id: &str) -> Result<Option<SessionInfo>, String> {
    let store = open_local_store(cfg)?;
    store.get_session(id).map_err(|e| format!("{e:?}"))
}

pub(super) fn create_new_session(cfg: &Config) -> Result<String, String> {
    let mut store = open_local_store(cfg)?;
    let cwd = cfg.cwd.to_string_lossy().into_owned();
    let opts = match &cfg.session {
        Some(id) => {
            if let Some(info) = store.get_session(id).map_err(|e| format!("{e:?}"))?
                && info.id == *id
            {
                return Err(format!("session {id} already exists"));
            }
            SessionOptions {
                id: Some(id.clone()),
                ..SessionOptions::default()
            }
        }
        None => SessionOptions::default(),
    };
    let sid = store
        .create_session(&cwd, opts)
        .map_err(|e| format!("{e:?}"))?;
    let _ = store.flush();
    Ok(sid)
}
