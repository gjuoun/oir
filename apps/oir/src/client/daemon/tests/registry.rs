//! daemon.json registry tests (OIR-191): 0600 atomic write, read-back,
//! pid-matched removal, HOME-derived path.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::{
    DaemonRegistry, read_registry, registry_path_from_env, remove_registry_if_pid, write_registry,
};

fn sample(pid: u32) -> DaemonRegistry {
    DaemonRegistry {
        pid,
        port: 54321,
        token: "tok-1".to_owned(),
        socket: "/tmp/x/daemon.sock".to_owned(),
        version: "9.9.9".to_owned(),
        started_at: 123,
    }
}

fn temp_path(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oir-registry-test-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(".oir").join("daemon.json")
}

#[test]
fn registry_atomic_write_0600_and_read_back() {
    let path = temp_path("write");
    let info = sample(4242);
    write_registry(&path, &info).unwrap();
    assert_eq!(read_registry(&path), Some(info));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "daemon.json must be 0600: {mode:o}");
    }
    // No temp file left behind.
    let parent = path.parent().unwrap();
    let names: Vec<String> = std::fs::read_dir(parent)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["daemon.json".to_owned()], "{names:?}");
    let _ = std::fs::remove_dir_all(parent.parent().unwrap());
}

#[test]
fn registry_remove_only_when_pid_matches() {
    let path = temp_path("remove");
    write_registry(&path, &sample(111)).unwrap();
    remove_registry_if_pid(&path, 222);
    assert!(path.exists(), "another daemon's entry must survive");
    remove_registry_if_pid(&path, 111);
    assert!(!path.exists(), "own entry is removed on exit");
    let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
}

#[test]
fn registry_path_comes_from_env_home() {
    let mut env = BTreeMap::new();
    env.insert("HOME".to_owned(), "/tmp/some-home".to_owned());
    assert_eq!(
        registry_path_from_env(&env),
        Some(PathBuf::from("/tmp/some-home/.oir/daemon.json"))
    );
    assert_eq!(registry_path_from_env(&BTreeMap::new()), None);
}
