use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Notify;

use super::{BindOutcome, bind_with_stale};
use crate::client::daemon::connection::handle_connection;
use crate::client::daemon::paths::DaemonPaths;
use crate::client::daemon::proto::{self, ErrorKind, Line, Request, RunOverrides, RunPrompt};

fn temp_dir(name: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("oir-server-{name}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn server_version_mismatch_errors_and_triggers_shutdown() {
    let dir = temp_dir("version");
    let (client, server) = UnixStream::pair().unwrap();
    let shutdown = Rc::new(Notify::new());
    let log = dir.join("daemon.log");
    let req = Request::Run {
        version: "0.0.0-other".to_owned(),
        cwd: "/tmp".to_owned(),
        overrides: RunOverrides::default(),
        prompt: RunPrompt::default(),
        env: BTreeMap::new(),
    };
    let encoded = proto::encode_request(&req).unwrap();
    let server_fut = handle_connection(
        server,
        shutdown.clone(),
        log,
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
    match response {
        Line::Error { kind, message } => {
            assert_eq!(kind, ErrorKind::VersionMismatch);
            assert!(message.contains("does not match"), "{message}");
        }
        other => panic!("expected version_mismatch error, got {other:?}"),
    }
    tokio::time::timeout(Duration::from_millis(200), shutdown.notified())
        .await
        .expect("version mismatch must trigger shutdown");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn server_shutdown_request_acks_and_notifies_shutdown() {
    let dir = temp_dir("shutdown");
    let (client, server) = UnixStream::pair().unwrap();
    let shutdown = Rc::new(Notify::new());
    let log = dir.join("daemon.log");
    let encoded = proto::encode_request(&Request::Shutdown).unwrap();
    let server_fut = handle_connection(
        server,
        shutdown.clone(),
        log,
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
    assert_eq!(response, Line::Shutdown);
    tokio::time::timeout(Duration::from_millis(200), shutdown.notified())
        .await
        .expect("shutdown request must trigger daemon shutdown");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn server_bind_reports_already_running_when_daemon_alive() {
    let dir = temp_dir("alive");
    let paths = DaemonPaths::for_dir(&dir);
    let listener = UnixListener::bind(&paths.socket).unwrap();
    let outcome = bind_with_stale(&paths).await.unwrap();
    assert!(matches!(outcome, BindOutcome::AlreadyRunning));
    drop(listener);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn server_bind_replaces_stale_socket() {
    let dir = temp_dir("stale");
    let paths = DaemonPaths::for_dir(&dir);
    {
        let _listener = UnixListener::bind(&paths.socket).unwrap();
    }
    assert!(
        paths.socket.exists(),
        "stale socket file should remain after close"
    );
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
    let dir = temp_dir("starting");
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
    assert!(
        !starter.is_finished(),
        "starter must wait for the startup lock"
    );
    assert!(
        paths.socket.exists(),
        "socket must not be removed while the starter holds the lock"
    );
    drop(lock);
    let outcome = tokio::time::timeout(Duration::from_secs(2), &mut starter)
        .await
        .expect("starter must finish after lock release")
        .unwrap()
        .unwrap();
    assert!(matches!(outcome, BindOutcome::AlreadyRunning));
    assert!(paths.socket.exists(), "live socket must survive");
    drop(listener);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn server_bind_serializes_concurrent_starters() {
    let dir = temp_dir("race");
    let paths = DaemonPaths::for_dir(&dir);
    let (a, b) = tokio::join!(
        async {
            match bind_with_stale(&paths).await.unwrap() {
                BindOutcome::Bound { listener, lock } => {
                    drop(lock);
                    Some(listener)
                }
                BindOutcome::AlreadyRunning => None,
            }
        },
        async {
            match bind_with_stale(&paths).await.unwrap() {
                BindOutcome::Bound { listener, lock } => {
                    drop(lock);
                    Some(listener)
                }
                BindOutcome::AlreadyRunning => None,
            }
        }
    );
    let bound = usize::from(a.is_some()) + usize::from(b.is_some());
    assert_eq!(bound, 1, "exactly one concurrent starter may bind");
    drop(a);
    drop(b);
    let _ = std::fs::remove_dir_all(&dir);
}
