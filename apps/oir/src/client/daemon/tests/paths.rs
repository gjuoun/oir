use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{DaemonPaths, hash_socket_path, socket_path};

#[test]
fn paths_short_config_dir_lives_under_config_dir() {
    let dir = PathBuf::from("/tmp/oir-short-cfg");
    let paths = DaemonPaths::for_dir(&dir);
    assert_eq!(paths.dir, dir);
    assert_eq!(paths.socket, dir.join("daemon.sock"));
    assert_eq!(paths.pid, dir.join("daemon.pid"));
    assert_eq!(paths.log, dir.join("daemon.log"));
    assert_eq!(paths.lock, dir.join("daemon.lock"));
    assert_eq!(paths.profile, "default");
    assert_eq!(paths.registry, dir.join("daemon.json"));
    assert!(paths.socket.as_os_str().len() <= super::MAX_SOCKET_PATH_BYTES);
}

#[test]
fn paths_long_config_dir_falls_back_to_deterministic_tmp_hash() {
    let long = Path::new("/tmp/oir-very-long-config-dir-").join("x".repeat(120));
    assert!(long.join("daemon.sock").as_os_str().len() > super::MAX_SOCKET_PATH_BYTES);
    let paths = DaemonPaths::for_dir(&long);
    let hash = hash_socket_path(&long);
    assert_eq!(paths.socket, hash);
    let name = hash
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    assert!(name.starts_with("oir-"), "{name}");
    assert!(
        Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("sock")),
        "{name}"
    );
    assert_eq!(name.len(), "oir-".len() + 12 + ".sock".len(), "{name}");
    assert_eq!(hash.parent(), Some(Path::new("/tmp")));
    assert_eq!(socket_path(&long), hash, "hash must be deterministic");
    assert_eq!(DaemonPaths::for_dir(&long).pid, long.join("daemon.pid"));
    assert_eq!(DaemonPaths::for_dir(&long).log, long.join("daemon.log"));
    assert_eq!(DaemonPaths::for_dir(&long).lock, long.join("daemon.lock"));
}

#[test]
fn paths_from_env_uses_oir_config_dir() {
    let mut env = BTreeMap::new();
    env.insert("OIR_CONFIG_DIR".to_owned(), "/tmp/oir-env-cfg".to_owned());
    let paths = DaemonPaths::from_env(&env);
    assert_eq!(paths.dir, PathBuf::from("/tmp/oir-env-cfg"));
    assert_eq!(paths.profile, "default");
    assert_eq!(paths.socket, PathBuf::from("/tmp/oir-env-cfg/daemon.sock"));
    assert_eq!(paths.pid, PathBuf::from("/tmp/oir-env-cfg/daemon.pid"));
    assert_eq!(paths.log, PathBuf::from("/tmp/oir-env-cfg/daemon.log"));
    assert_eq!(paths.lock, PathBuf::from("/tmp/oir-env-cfg/daemon.lock"));
}

#[test]
fn paths_from_env_honors_profile_and_home_registry() {
    let mut env = BTreeMap::new();
    env.insert("HOME".to_owned(), "/tmp/oir-home".to_owned());
    env.insert("OIR_PROFILE".to_owned(), "oir-relay".to_owned());
    let paths = DaemonPaths::from_env(&env);
    assert_eq!(paths.profile, "relay");
    assert_eq!(paths.dir, PathBuf::from("/tmp/oir-home/.oir/profile/relay"));
    assert_eq!(
        paths.registry,
        PathBuf::from("/tmp/oir-home/.oir/daemon.json")
    );
    let explicit = DaemonPaths::from_env_for_profile(&env, Some("headless"));
    assert_eq!(explicit.profile, "headless");
    assert_eq!(
        explicit.dir,
        PathBuf::from("/tmp/oir-home/.oir/profile/headless")
    );
}
