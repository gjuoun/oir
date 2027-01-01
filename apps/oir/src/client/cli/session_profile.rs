//! Client-side session-profile resolution (OIR-191): `--profile`
//! selects the config root only at launch (new session / `-p`);
//! continue (`-c`) and the `session steer|queue|stop|show`
//! subcommands carry no `--profile` — they take the profile recorded
//! on the session row instead. This scans the profile roots under
//! `$HOME/.oir/profile/*` (read-only) for the session / latest-for-cwd
//! record and returns its profile. With `OIR_CONFIG_DIR` set there is
//! a single config root and the env/default profile applies.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::kernel::config::profile_from_env;
use crate::kernel::store::{latest_profile_created_in_db, session_profile_in_db};

/// Resolves the profile for a session-targeted operation. An explicit
/// profile (CLI `--profile` or launch-time resolution) wins; otherwise
/// the session row's profile, else `$OIR_PROFILE`, else `default`.
pub(super) fn resolve_session_profile(
    env: &BTreeMap<String, String>,
    explicit: Option<&str>,
    session_id: Option<&str>,
    cwd: Option<&Path>,
) -> String {
    let from_env = || {
        profile_from_env(env, explicit)
            .unwrap_or_else(|_| crate::kernel::config::DEFAULT_PROFILE.to_owned())
    };
    if explicit.is_some() || env.get("OIR_CONFIG_DIR").is_some_and(|v| !v.is_empty()) {
        return from_env();
    }
    let Some(home) = env
        .get("HOME")
        .map(String::as_str)
        .filter(|v| !v.is_empty())
    else {
        return from_env();
    };
    let root = PathBuf::from(home).join(".oir").join("profile");
    let mut dbs: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&root) {
        for entry in entries.flatten() {
            let db = entry.path().join("oir.db");
            if db.is_file() {
                dbs.push(db);
            }
        }
    }
    dbs.sort();
    if let Some(id) = session_id.filter(|s| !s.is_empty()) {
        for db in &dbs {
            if let Some(profile) = session_profile_in_db(db, id)
                && !profile.is_empty()
            {
                return profile;
            }
        }
    }
    if let Some(cwd) = cwd {
        let cwd_s = cwd.to_string_lossy();
        let mut best: Option<(String, i64)> = None;
        for db in &dbs {
            if let Some((profile, created)) = latest_profile_created_in_db(db, &cwd_s)
                && best.as_ref().is_none_or(|(_, t)| created > *t)
            {
                best = Some((profile, created));
            }
        }
        if let Some((profile, _)) = best
            && !profile.is_empty()
        {
            return profile;
        }
    }
    from_env()
}
#[cfg(test)]
#[path = "../../../tests/unit/client/cli/session_profile_inline_tests.rs"]
mod tests;
