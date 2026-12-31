//! `oir ui`: open the embedded web panel in the browser (OIR-193).
//!
//! Resolves the selected profile's per-config `daemon.json` (never the
//! global `~/.oir/daemon.json` registry, which may belong to another
//! profile), auto-starts that profile's daemon when it is not running,
//! prints `http://127.0.0.1:<port>/#token=<token>`, and opens it with
//! the platform opener. Opener failure is non-fatal. Without the `ui`
//! feature the command still parses but reports the missing feature
//! and exits nonzero.

#[cfg(feature = "ui")]
use std::collections::BTreeMap;
#[cfg(feature = "ui")]
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[cfg(any(feature = "ui", test))]
use serde::Deserialize;

#[cfg(feature = "ui")]
use crate::client::daemon::paths::DaemonPaths;
#[cfg(feature = "ui")]
use crate::client::daemon::spawn;

#[cfg(any(feature = "ui", test))]
/// Per-config daemon HTTP discovery record (`<config dir>/daemon.json`,
/// written by the daemon HTTP plane).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(super) struct UiDaemonInfo {
    pub(super) port: u16,
    pub(super) token: String,
    #[allow(dead_code)]
    pub(super) pid: Option<u32>,
}

#[cfg(any(feature = "ui", test))]
/// Pure URL builder: loopback panel URL carrying the token fragment.
pub(super) fn ui_url(port: u16, token: &str) -> String {
    format!("http://127.0.0.1:{port}/#token={token}")
}

#[cfg(any(feature = "ui", test))]
/// Parses a per-config `daemon.json` body; malformed input is `None`.
pub(super) fn parse_ui_daemon(text: &str) -> Option<UiDaemonInfo> {
    serde_json::from_str(text).ok()
}

#[cfg(feature = "ui")]
/// Reads and parses the per-config `daemon.json` at `path`.
pub(super) fn read_ui_daemon(path: &Path) -> Option<UiDaemonInfo> {
    parse_ui_daemon(&std::fs::read_to_string(path).ok()?)
}

#[cfg(any(feature = "ui", test))]
/// Usable only with a real port and a non-empty token.
pub(super) fn usable(info: &UiDaemonInfo) -> bool {
    info.port > 0 && !info.token.is_empty()
}

#[cfg(any(feature = "ui", test))]
/// Usable AND owned by the expected daemon pid. The per-config
/// daemon.json is only removed on graceful stop, so after an
/// unclean exit a stale record (dead pid port/token) can survive;
/// requiring info.pid == expected (the live pid-file pid) rejects
/// that stale snapshot until the new daemon rewrites the record.
/// A record with no pid is never usable here: the HTTP plane always
/// writes one, so a pid-less record cannot be tied to a live daemon.
pub(super) fn usable_for_pid(info: &UiDaemonInfo, expected: Option<u32>) -> bool {
    usable(info)
        && match expected {
            Some(pid) => info.pid == Some(pid),
            None => info.pid.is_some(),
        }
}

#[cfg(feature = "ui")]
/// Path of the per-config `daemon.json` for these daemon paths.
pub(super) fn per_config_daemon_json(paths: &DaemonPaths) -> PathBuf {
    paths.dir.join("daemon.json")
}

#[cfg(feature = "ui")]
/// Polls (bounded) for a usable per-config `daemon.json` after start.
fn wait_usable(paths: &DaemonPaths, path: &Path) -> Option<UiDaemonInfo> {
    let start = std::time::Instant::now();
    loop {
        // Re-read the pid file each poll: a stale record has the OLD pid.
        let expected = spawn::read_pid(paths);
        if expected.is_some()
            && let Some(info) = read_ui_daemon(path).filter(|i| usable_for_pid(i, expected))
        {
            return Some(info);
        }
        if start.elapsed() >= spawn::READY_TIMEOUT {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[cfg(feature = "ui")]
async fn resolve_info(paths: &DaemonPaths) -> Result<UiDaemonInfo, String> {
    let json = per_config_daemon_json(paths);
    let state = spawn::status(paths).await;
    if state.running
        && let Some(info) = read_ui_daemon(&json).filter(|i| usable_for_pid(i, state.pid))
    {
        return Ok(info);
    }
    // Not running (or stale/missing per-config record): start it.
    let _ = spawn::start(paths).await?;
    wait_usable(paths, &json).ok_or_else(|| {
        format!(
            "daemon started but {} has no usable port/token",
            json.display()
        )
    })
}

#[cfg(feature = "ui")]
/// Opens `url` with the platform opener; failures are ignored by callers.
pub(super) fn open_browser(url: &str) {
    let mut cmd = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", "", url]);
        let _ = c
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        return;
    } else {
        std::process::Command::new("xdg-open")
    };
    if !cfg!(windows) {
        cmd.arg(url);
    }
    let _ = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// `oir ui` entry (pre-config, like `serve`): no config is loaded.
pub(super) fn run_ui(profile: Option<&str>) -> ExitCode {
    #[cfg(not(feature = "ui"))]
    {
        let _ = profile;
        eprintln!(
            "oir: this oir binary was built without the ui feature; \
             use an oir-ui-* release asset (built with --features ui) to open the web UI"
        );
        ExitCode::from(1)
    }
    #[cfg(feature = "ui")]
    {
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                eprintln!("oir: failed to start runtime: {e}");
                return ExitCode::from(1);
            }
        };
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let paths = DaemonPaths::from_env_for_profile(&env, profile);
        match rt.block_on(resolve_info(&paths)) {
            Ok(info) => {
                let url = ui_url(info.port, &info.token);
                println!("{url}");
                open_browser(&url);
                ExitCode::SUCCESS
            }
            Err(msg) => {
                eprintln!("oir: {msg}");
                ExitCode::from(1)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_ui_daemon, ui_url, usable, usable_for_pid};

    #[test]
    fn cli_ui_parses_as_command() {
        let cli = super::super::args::Cli::try_parse_from(["oir", "ui"]).unwrap();
        assert_eq!(cli.command, Some(super::super::args::Command::Ui));
        assert!(cli.prompt.is_none());
        assert!(super::super::args::validate_cli_conflicts(&cli).is_ok());
        assert!(super::super::args::Cli::try_parse_from(["oir", "ui", "extra"]).is_err());
    }

    #[test]
    fn url_carries_token_fragment() {
        assert_eq!(
            ui_url(8787, "tok123"),
            "http://127.0.0.1:8787/#token=tok123"
        );
    }

    #[test]
    fn parses_per_config_daemon_json() {
        let info =
            parse_ui_daemon(r#"{"addr":"127.0.0.1:9123","port":9123,"token":"abc","pid":42}"#)
                .unwrap();
        assert_eq!(info.port, 9123);
        assert_eq!(info.token, "abc");
        assert!(usable(&info));
        assert!(parse_ui_daemon("not json").is_none());
        let empty = parse_ui_daemon(r#"{"port":0,"token":"","pid":1}"#).unwrap();
        assert!(!usable(&empty));
    }

    #[test]
    fn usable_for_pid_rejects_stale_and_pidless_records() {
        let fresh = parse_ui_daemon(r#"{"port":9123,"token":"abc","pid":42}"#).unwrap();
        assert!(usable_for_pid(&fresh, Some(42)));
        // Stale record from a dead daemon: pid no longer matches the pid file.
        assert!(!usable_for_pid(&fresh, Some(43)));
        let pidless = parse_ui_daemon(r#"{"port":9123,"token":"abc"}"#).unwrap();
        assert!(usable(&pidless));
        assert!(!usable_for_pid(&pidless, Some(42)));
        assert!(!usable_for_pid(&pidless, None));
    }

    #[cfg(feature = "ui")]
    #[test]
    fn wait_usable_rejects_stale_daemon_json_until_rewritten() {
        use std::time::Duration;

        use super::{per_config_daemon_json, wait_usable};
        use crate::client::daemon::paths::DaemonPaths;

        let dir = std::env::temp_dir().join(format!("oir-ui-stale-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let paths = DaemonPaths::for_dir(&dir);
        // New daemon already rewrote the pid file; daemon.json is stale.
        std::fs::write(&paths.pid, "222002").unwrap();
        let json = per_config_daemon_json(&paths);
        std::fs::write(
            &json,
            r#"{"addr":"127.0.0.1:11111","port":11111,"token":"stale","pid":111001}"#,
        )
        .unwrap();
        let json2 = json.clone();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::write(
                &json2,
                r#"{"addr":"127.0.0.1:22222","port":22222,"token":"fresh","pid":222002}"#,
            )
            .unwrap();
        });
        let info = wait_usable(&paths, &json).expect("fresh record after rewrite");
        writer.join().unwrap();
        assert_eq!(info.pid, Some(222_002), "stale pid must never be returned");
        assert_eq!(info.port, 22222);
        assert_eq!(info.token, "fresh");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
