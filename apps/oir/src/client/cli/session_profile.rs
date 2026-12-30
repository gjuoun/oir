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
mod tests {
    use std::collections::BTreeMap;

    use super::resolve_session_profile;
    use crate::client::cli::args::{Cli, Command, SessionCommand, validate_cli_conflicts};
    use crate::kernel::store::{SessionOptions, Store};

    #[test]
    fn profile_flag_parses_normalizes_and_gates_launch_only() {
        let cli = Cli::try_parse_from(["oir", "--profile", "oir-relay", "-p", "hi"]).unwrap();
        assert_eq!(cli.profile.as_deref(), Some("relay"));
        assert_eq!(cli.overrides().profile.as_deref(), Some("relay"));
        assert!(validate_cli_conflicts(&cli).is_ok());
        // continue / steer may not carry --profile: the session row decides.
        let cont = Cli::try_parse_from(["oir", "--profile", "relay", "-c", "hi"]).unwrap();
        let err = validate_cli_conflicts(&cont).unwrap_err();
        assert!(err.contains("--profile"), "{err}");
        let steer =
            Cli::try_parse_from(["oir", "--profile", "relay", "session", "steer", "s_1", "x"])
                .unwrap();
        assert!(matches!(
            steer.command,
            Some(Command::Session(SessionCommand::Steer { .. }))
        ));
        let err = validate_cli_conflicts(&steer).unwrap_err();
        assert!(err.contains("--profile"), "{err}");
        assert!(Cli::try_parse_from(["oir", "--profile", "../evil", "hi"]).is_err());
    }

    #[test]
    fn session_profile_resolution_reads_the_session_row() {
        let root = std::env::temp_dir().join(format!("oir-session-profile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let relay_dir = root.join(".oir").join("profile").join("relay");
        std::fs::create_dir_all(&relay_dir).unwrap();
        let db = relay_dir.join("oir.db");
        let sid = {
            let mut store = Store::open(&db).unwrap();
            let sid = store
                .create_session("/tmp/work", SessionOptions::default())
                .unwrap();
            store.set_profile(&sid, "relay").unwrap();
            sid
        };
        let env: BTreeMap<String, String> =
            BTreeMap::from([("HOME".to_string(), root.display().to_string())]);
        // By session id (steer/queue path): the row's profile wins.
        assert_eq!(
            resolve_session_profile(&env, None, Some(&sid), None),
            "relay"
        );
        // By cwd (continue path): latest session for the cwd.
        assert_eq!(
            resolve_session_profile(&env, None, None, Some(std::path::Path::new("/tmp/work"))),
            "relay"
        );
        // Unknown session falls back to default.
        assert_eq!(
            resolve_session_profile(&env, None, Some("s_nope"), None),
            "default"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
