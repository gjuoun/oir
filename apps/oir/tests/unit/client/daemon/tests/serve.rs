use super::{
    HTTP_FILE_GRACE, HTTP_PLANE_DELAY, StartOutcome, start, status, wait_gone, wait_http_deferral,
};
use crate::client::daemon::client::shutdown;
use crate::client::daemon::paths::DaemonPaths;
use crate::client::daemon::proto::{self, Line, Request};
use crate::client::daemon::test_support::TempTree;
use std::collections::BTreeMap;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
const STALE_SOCKET_ENV: &str = "OIR_TEST_STALE_SOCKET";
const STALE_HELPER: &str = "client::daemon::spawn::tests::stale_socket_helper";
fn temp_paths(name: &str) -> (TempTree, DaemonPaths) {
    let tree = TempTree::new("oir-serve", name);
    let paths = DaemonPaths::for_dir(tree.cfg());
    (tree, paths)
}
/// Helper run in a short-lived child process by
/// `serve_status_not_running_on_stale_socket`: binds the socket at
/// `$OIR_TEST_STALE_SOCKET` and exits, leaving a genuinely stale socket
/// file behind with no live listener fd in any process. No-op otherwise.
#[tokio::test]
async fn stale_socket_helper() {
    let Ok(path) = std::env::var(STALE_SOCKET_ENV) else {
        return;
    };
    let listener = UnixListener::bind(&path).unwrap();
    drop(listener);
}
#[tokio::test]
async fn serve_status_not_running_without_socket() {
    let (_tree, paths) = temp_paths("cold");
    let state = status(&paths).await;
    assert!(!state.running, "cold status not running");
    assert_eq!(state.pid, None, "cold status pid");
}
#[tokio::test]
async fn serve_status_reports_running_and_pid() {
    let (_tree, paths) = temp_paths("running");
    std::fs::write(&paths.pid, "4242\n").unwrap();
    let listener = UnixListener::bind(&paths.socket).unwrap();
    let state = status(&paths).await;
    assert!(state.running, "live socket reports running");
    assert_eq!(state.pid, Some(4242), "running pid");
    drop(listener);
}
#[tokio::test]
async fn serve_status_not_running_on_stale_socket() {
    let (_tree, paths) = temp_paths("stale");
    // Bind in a child process that exits: on macOS FD_CLOEXEC is set in a
    // second syscall after socket(), so a listener bound here can be
    // inherited by a concurrently spawned child and keep accepting after
    // drop. A child-owned listener closes with its process, leaving a
    // deterministic stale socket file.
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--exact")
        .arg(STALE_HELPER)
        .env(STALE_SOCKET_ENV, &paths.socket)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(child.success(), "helper failed to bind stale socket");
    assert!(paths.socket.exists(), "stale socket file remains");
    let state = status(&paths).await;
    assert!(!state.running, "stale socket not running");
}
#[tokio::test]
async fn serve_start_reports_already_running() {
    let (_tree, paths) = temp_paths("already");
    std::fs::write(&paths.pid, "4242\n").unwrap();
    let _listener = UnixListener::bind(&paths.socket).unwrap();
    match start(&paths).await.unwrap() {
        StartOutcome::AlreadyRunning { pid } => assert_eq!(pid, Some(4242)),
        StartOutcome::Started { .. } => panic!("must not spawn when daemon listens"),
    }
}
#[tokio::test]
async fn serve_shutdown_returns_none_when_not_running() {
    let (_tree, paths) = temp_paths("none");
    assert_eq!(shutdown(&paths).await.unwrap(), None);
}
#[tokio::test]
async fn serve_shutdown_sends_request_and_waits_gone() {
    let (_tree, paths) = temp_paths("stop");
    std::fs::write(&paths.pid, format!("{}\n", std::process::id())).unwrap();
    let listener = UnixListener::bind(&paths.socket).unwrap();
    let socket = paths.socket.clone();
    let pid_path = paths.pid.clone();
    let fake = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let __a = proto::decode_request(line.trim_end()).unwrap();
        assert_eq!(__a, Request::Shutdown);
        let ack = proto::encode_line(&Line::Shutdown).unwrap();
        write_half.write_all(ack.as_bytes()).await.unwrap();
        write_half.write_all(b"\n").await.unwrap();
        write_half.flush().await.unwrap();
        drop(reader);
        drop(write_half);
        drop(listener);
        let _ = std::fs::remove_file(&socket);
        let _ = std::fs::remove_file(&pid_path);
    });
    let stopped = shutdown(&paths).await.unwrap();
    assert_eq!(stopped, Some(std::process::id()));
    fake.await.unwrap();
    assert!(!paths.socket.exists(), "socket gone after shutdown");
    assert!(!paths.pid.exists(), "pid gone after shutdown");
}
#[tokio::test(start_paused = true)]
async fn serve_wait_gone_times_out_while_socket_listens() {
    let (_tree, paths) = temp_paths("waitgone");
    let listener = UnixListener::bind(&paths.socket).unwrap();
    // A waiting client connects and immediately drops its stream; the accept
    // loop must survive any transient accept error, or the listener dies and
    // wait_gone sees the socket as gone before its timeout.
    let accept = tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => drop(stream),
                Err(_) => tokio::task::yield_now().await,
            }
        }
    });
    let __c1 = wait_gone(&paths).await;
    let err = __c1.expect_err("listener keeps it alive");
    assert!(err.contains("did not stop"), "{err}");
    accept.abort();
}

#[derive(Debug, PartialEq)]
enum EnvChange {
    Removed,
    Set(String),
}

fn env_change(cmd: &std::process::Command, key: &str) -> Option<EnvChange> {
    cmd.get_envs().find(|(k, _)| *k == key).map(|(_, v)| {
        v.map_or(EnvChange::Removed, |v| {
            EnvChange::Set(v.to_string_lossy().into_owned())
        })
    })
}

fn spawn_env_cmd(
    paths: &DaemonPaths,
    eager: bool,
    inherited: &[(&str, &str)],
) -> std::process::Command {
    let map: BTreeMap<String, String> = inherited
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    let mut cmd = std::process::Command::new("oir");
    super::apply_spawn_env(&mut cmd, paths, eager, &map);
    cmd
}

#[test]
fn spawn_env_eager_and_profile_rules() {
    let (_tree, mut paths) = temp_paths("spawnenv");
    // Lazy: inherited OIR_DAEMON_EAGER is removed; default profile is not injected.
    let cmd = spawn_env_cmd(&paths, false, &[("OIR_DAEMON_EAGER", "0")]);
    assert_eq!(
        env_change(&cmd, "OIR_DAEMON_EAGER"),
        Some(EnvChange::Removed)
    );
    assert_eq!(env_change(&cmd, "OIR_PROFILE"), None);
    // Eager: OIR_DAEMON_EAGER=1.
    let cmd = spawn_env_cmd(&paths, true, &[]);
    assert_eq!(
        env_change(&cmd, "OIR_DAEMON_EAGER"),
        Some(EnvChange::Set("1".to_owned()))
    );
    // Inherited OIR_PROFILE already resolving paths.profile is untouched.
    paths.profile = "relay".to_owned();
    let cmd = spawn_env_cmd(&paths, false, &[("OIR_PROFILE", "relay")]);
    assert_eq!(env_change(&cmd, "OIR_PROFILE"), None);
    let cmd = spawn_env_cmd(&paths, false, &[("OIR_PROFILE", "oir-relay")]);
    assert_eq!(env_change(&cmd, "OIR_PROFILE"), None);
    // CLI --profile relay with no env profile injects it.
    let cmd = spawn_env_cmd(&paths, false, &[]);
    assert_eq!(
        env_change(&cmd, "OIR_PROFILE"),
        Some(EnvChange::Set("relay".to_owned()))
    );
    // Mismatched inherited profile is overridden.
    let cmd = spawn_env_cmd(&paths, false, &[("OIR_PROFILE", "default")]);
    assert_eq!(
        env_change(&cmd, "OIR_PROFILE"),
        Some(EnvChange::Set("relay".to_owned()))
    );
    paths.profile = "default".to_owned();
    let cmd = spawn_env_cmd(&paths, false, &[("OIR_PROFILE", "relay")]);
    assert_eq!(
        env_change(&cmd, "OIR_PROFILE"),
        Some(EnvChange::Set("default".to_owned()))
    );
}

#[test]
fn http_plane_deferral_only_for_eager() {
    assert!(
        HTTP_PLANE_DELAY < HTTP_FILE_GRACE,
        "deferral must fit inside the serve-start grace"
    );
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(()).unwrap();
    let start = std::time::Instant::now();
    let skipped = wait_http_deferral(&rx, false);
    assert!(!skipped, "lazy daemon starts the HTTP plane immediately");
    assert!(
        start.elapsed() < HTTP_PLANE_DELAY,
        "lazy daemon must not wait"
    );
    assert!(rx.try_recv().is_ok(), "lazy path leaves a pending cancel");
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let start = std::time::Instant::now();
    let skipped = wait_http_deferral(&rx, true);
    assert!(!skipped, "eager daemon starts after the deferral");
    assert!(start.elapsed() >= HTTP_PLANE_DELAY, "eager waits the delay");
    tx.send(()).unwrap();
    let start = std::time::Instant::now();
    assert!(wait_http_deferral(&rx, true), "cancel skips the plane");
    assert!(
        start.elapsed() < HTTP_PLANE_DELAY,
        "queued cancel returns before the deferral elapses"
    );
    drop(tx);
    assert!(
        wait_http_deferral(&rx, true),
        "dropped sender skips the plane"
    );
}
