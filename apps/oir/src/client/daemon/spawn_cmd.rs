//! Daemon Command construction: one env snapshot per spawn, an
//! inherited OIR_DAEMON_EAGER never leaks, and the child is detached
//! into its own process group.

use std::collections::BTreeMap;
use std::process::Command;

use super::paths::DaemonPaths;
use super::spawn::apply_spawn_env;

/// Detached daemon command for `oir __daemon`. `env` is the caller's
/// already-collected process env snapshot: the prespawn path passes the
/// map it already built for config/paths instead of walking
/// `std::env::vars()` a second time; `None` collects it here.
pub(super) fn daemon_command(
    paths: &DaemonPaths,
    eager: bool,
    env: Option<&BTreeMap<String, String>>,
) -> Result<Command, String> {
    let exe =
        std::env::current_exe().map_err(|e| format!("failed to locate oir executable: {e}"))?;
    let mut command = Command::new(exe);
    command.arg("__daemon");
    let collected;
    let inherited = if let Some(snapshot) = env {
        snapshot
    } else {
        collected = std::env::vars().collect::<BTreeMap<String, String>>();
        &collected
    };
    apply_spawn_env(&mut command, paths, eager, inherited);
    // Detach into its own process group (Unix) / process group via
    // CREATE_NEW_PROCESS_GROUP (Windows) so terminal Ctrl-C and job
    // teardown of the client never take the daemon with them.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0000_0200);
    }
    Ok(command)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    enum Change {
        Removed,
        Set(String),
    }

    fn env_change(cmd: &Command, key: &str) -> Option<Change> {
        cmd.get_envs().find(|(k, _)| *k == key).map(|(_, v)| {
            v.map_or(Change::Removed, |v| {
                Change::Set(v.to_string_lossy().into_owned())
            })
        })
    }

    /// The prespawn path passes the env snapshot it already collected:
    /// `daemon_command` keys the child env from that map instead of
    /// re-reading `std::env::vars()` a second time.
    #[test]
    fn daemon_command_uses_explicit_env_snapshot() {
        let home = std::env::temp_dir().join(format!("oir_spawn_cmd_{}", std::process::id()));
        let env = BTreeMap::from([
            ("HOME".to_string(), home.display().to_string()),
            ("OIR_PROFILE".to_string(), "explicit".to_string()),
        ]);
        let paths = DaemonPaths::from_env_for_profile(&env, Some("explicit"));
        let cmd = daemon_command(&paths, true, Some(&env)).unwrap();
        assert_eq!(
            env_change(&cmd, "OIR_PROFILE"),
            None,
            "snapshot resolves paths.profile: no injection"
        );
        assert_eq!(
            env_change(&cmd, "OIR_DAEMON_EAGER"),
            Some(Change::Set("1".to_owned()))
        );
        // No snapshot (None) falls back to the real process env, which has
        // no OIR_PROFILE=explicit here, so the profile is injected.
        let cmd = daemon_command(&paths, false, None).unwrap();
        assert_eq!(
            env_change(&cmd, "OIR_PROFILE"),
            Some(Change::Set("explicit".to_owned()))
        );
        assert_eq!(env_change(&cmd, "OIR_DAEMON_EAGER"), Some(Change::Removed));
    }
}
