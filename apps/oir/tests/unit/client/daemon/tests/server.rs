use super::{BindOutcome, bind_with_stale};
use crate::client::daemon::connection::handle_connection;
use crate::client::daemon::paths::DaemonPaths;
use crate::client::daemon::proto::{self, ErrorKind, Line, Request, RunOverrides, RunPrompt};
use crate::client::daemon::test_support::temp_dir;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Notify;
/// Send one request line over a socket pair and return the decoded reply
/// plus the shutdown notify the server task holds.
async fn exchange(dir: &std::path::Path, req: &Request) -> (Line, Rc<Notify>) {
    let (client, server) = UnixStream::pair().unwrap();
    let shutdown = Rc::new(Notify::new());
    let encoded = proto::encode_request(req).unwrap();
    let server_fut = handle_connection(
        server,
        shutdown.clone(),
        dir.join("daemon.log"),
        std::sync::Arc::new(super::super::shared::Shared::default()),
    );
    let client_fut = async move {
        let (read_half, mut write_half) = client.into_split();
        write_half.write_all(encoded.as_bytes()).await.unwrap();
        write_half.write_all(b"\n").await.unwrap();
        write_half.flush().await.unwrap();
        let mut reader = BufReader::new(read_half);
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        proto::decode_line(line.trim_end()).unwrap()
    };
    let ((), response) = tokio::join!(server_fut, client_fut);
    (response, shutdown)
}
#[tokio::test]
async fn server_version_mismatch_errors_and_triggers_shutdown() {
    let dir = temp_dir("oir-server", "version");
    let req = Request::Run {
        version: "0.0.0-other".to_owned(),
        cwd: "/tmp".to_owned(),
        overrides: RunOverrides::default(),
        prompt: RunPrompt::default(),
        env: BTreeMap::new(),
    };
    let (response, shutdown) = exchange(&dir, &req).await;
    match response {
        Line::Error { kind, message } => {
            assert_eq!(kind, ErrorKind::VersionMismatch);
            assert!(message.contains("does not match"), "{message}");
        }
        other => panic!("expected version_mismatch error, got {other:?}"),
    }
    let __c1 = tokio::time::timeout(Duration::from_millis(200), shutdown.notified());
    __c1.await.expect("version mismatch must trigger shutdown");
    let _ = std::fs::remove_dir_all(&dir);
}
#[tokio::test]
async fn server_shutdown_request_acks_and_notifies_shutdown() {
    let dir = temp_dir("oir-server", "shutdown");
    let (response, shutdown) = exchange(&dir, &Request::Shutdown).await;
    assert_eq!(response, Line::Shutdown);
    tokio::time::timeout(Duration::from_millis(200), shutdown.notified())
        .await
        .expect("shutdown request must trigger daemon shutdown");
    let _ = std::fs::remove_dir_all(&dir);
}
#[tokio::test]
async fn server_bind_reports_already_running_when_daemon_alive() {
    let dir = temp_dir("oir-server", "alive");
    let paths = DaemonPaths::for_dir(&dir);
    let listener = UnixListener::bind(&paths.socket).unwrap();
    let outcome = bind_with_stale(&paths).await.unwrap();
    assert!(matches!(outcome, BindOutcome::AlreadyRunning));
    drop(listener);
    let _ = std::fs::remove_dir_all(&dir);
}
#[tokio::test]
async fn server_bind_replaces_stale_socket() {
    let dir = temp_dir("oir-server", "stale");
    let paths = DaemonPaths::for_dir(&dir);
    {
        let _listener = UnixListener::bind(&paths.socket).unwrap();
    }
    let __a = paths.socket.exists();
    assert!(__a, "stale socket file should remain after close");
    let outcome = bind_with_stale(&paths).await.unwrap();
    match outcome {
        BindOutcome::Bound { listener, lock } => {
            assert!(paths.socket.exists());
            drop(lock);
            drop(listener);
        }
        BindOutcome::AlreadyRunning => panic!("stale socket must not count as alive"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}
#[tokio::test]
async fn server_bind_waits_for_startup_lock_and_keeps_socket() {
    let dir = temp_dir("oir-server", "starting");
    let paths = DaemonPaths::for_dir(&dir);
    std::fs::create_dir_all(&paths.dir).unwrap();
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&paths.lock)
        .unwrap();
    lock.lock().unwrap();
    let listener = UnixListener::bind(&paths.socket).unwrap();
    let mut starter = tokio::spawn({
        let paths = paths.clone();
        async move { bind_with_stale(&paths).await }
    });
    tokio::time::sleep(Duration::from_millis(30)).await;
    let __a = !starter.is_finished();
    assert!(__a, "starter must wait for the startup lock");
    let __m = "socket must not be removed while the starter holds the lock";
    assert!(paths.socket.exists(), "{__m}");
    drop(lock);
    let __c2 = tokio::time::timeout(Duration::from_secs(2), &mut starter);
    let __c3 = __c2.await.expect("starter must finish after lock release");
    let outcome = __c3.unwrap().unwrap();
    assert!(matches!(outcome, BindOutcome::AlreadyRunning));
    assert!(paths.socket.exists(), "live socket must survive");
    drop(listener);
    let _ = std::fs::remove_dir_all(&dir);
}
async fn bound_or_none(
    paths: &DaemonPaths,
) -> Option<crate::client::daemon::server::DaemonListener> {
    match bind_with_stale(paths).await.unwrap() {
        BindOutcome::Bound { listener, lock } => {
            drop(lock);
            Some(listener)
        }
        BindOutcome::AlreadyRunning => None,
    }
}
#[tokio::test]
async fn server_bind_serializes_concurrent_starters() {
    let dir = temp_dir("oir-server", "race");
    let paths = DaemonPaths::for_dir(&dir);
    let (a, b) = tokio::join!(bound_or_none(&paths), bound_or_none(&paths));
    let bound_count = usize::from(a.is_some()) + usize::from(b.is_some());
    assert_eq!(bound_count, 1, "exactly one concurrent starter may bind");
    drop(a);
    drop(b);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn daemon_eager_only_for_exact_one() {
    use crate::client::daemon::spawn::eager_enabled;
    use std::ffi::OsStr;
    assert!(!eager_enabled(None));
    assert!(!eager_enabled(Some(OsStr::new("0"))));
    assert!(!eager_enabled(Some(OsStr::new("true"))));
    assert!(!eager_enabled(Some(OsStr::new(" 1"))));
    assert!(eager_enabled(Some(OsStr::new("1"))));
}
