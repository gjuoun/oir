use super::{parse_ui_daemon, ui_url, usable, usable_for_pid};
#[test]
fn cli_ui_parses_as_command() {
    let cli = super::super::args::Cli::try_parse_from(["oir", "ui"]).unwrap();
    assert_eq!(cli.command, Some(super::super::args::Command::Ui));
    assert!(cli.prompt.is_none(), "ui has no prompt");
    assert!(super::super::args::validate_cli_conflicts(&cli).is_ok());
    assert!(super::super::args::Cli::try_parse_from(["oir", "ui", "extra"]).is_err());
}
#[test]
fn url_and_daemon_json_parse_cases() {
    let __a = ui_url(8787, "tok123");
    let __b = "http://127.0.0.1:8787/#token=tok123";
    assert_eq!(__a, __b, "url carries token fragment");
    let info =
        parse_ui_daemon(r#"{"addr":"127.0.0.1:9123","port":9123,"token":"abc","pid":42}"#).unwrap();
    assert_eq!(info.port, 9123, "daemon json port");
    assert_eq!(info.token, "abc", "daemon json token");
    assert!(usable(&info), "fresh record usable");
    let __a = parse_ui_daemon("not json").is_none();
    assert!(__a, "garbage not parseable");
    let empty = parse_ui_daemon(r#"{"port":0,"token":"","pid":1}"#).unwrap();
    assert!(!usable(&empty), "empty record unusable");
}
#[test]
fn usable_for_pid_rejects_stale_and_pidless_records() {
    let fresh = parse_ui_daemon(r#"{"port":9123,"token":"abc","pid":42}"#).unwrap();
    // (case, pid arg, expected)
    for (case, pid, want) in [("matching", Some(42), true), ("stale", Some(43), false)] {
        assert_eq!(usable_for_pid(&fresh, pid), want, "{case}");
    }
    let pidless = parse_ui_daemon(r#"{"port":9123,"token":"abc"}"#).unwrap();
    assert!(usable(&pidless), "pidless record usable without pid check");
    // (case, pid arg)
    for (case, pid) in [("pidless-with-pid", Some(42)), ("pidless-no-pid", None)] {
        assert!(!usable_for_pid(&pidless, pid), "{case}");
    }
}
#[cfg(feature = "ui")]
#[test]
fn wait_usable_rejects_stale_daemon_json_until_rewritten() {
    use super::{per_config_daemon_json, wait_usable};
    use crate::client::daemon::paths::DaemonPaths;
    use std::time::Duration;
    let dir = std::env::temp_dir().join(format!("oir-ui-stale-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let paths = DaemonPaths::for_dir(&dir);
    // New daemon already rewrote the pid file; daemon.json is stale.
    std::fs::write(&paths.pid, "222002").unwrap();
    let json = per_config_daemon_json(&paths);
    let __a0 = r#"{"addr":"127.0.0.1:11111","port":11111,"token":"stale","pid":111001}"#;
    std::fs::write(&json, __a0).unwrap();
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
