use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Notify;

use super::{BindOutcome, bind_with_stale};
use crate::client::daemon::connection::handle_connection;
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
    let path = dir.join("daemon.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let outcome = bind_with_stale(&path).await.unwrap();
    assert!(matches!(outcome, BindOutcome::AlreadyRunning));
    drop(listener);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn server_bind_replaces_stale_socket() {
    let dir = temp_dir("stale");
    let path = dir.join("daemon.sock");
    {
        let _listener = UnixListener::bind(&path).unwrap();
    }
    assert!(path.exists(), "stale socket file should remain after close");
    let outcome = bind_with_stale(&path).await.unwrap();
    match outcome {
        BindOutcome::Bound(listener) => {
            assert!(path.exists());
            drop(listener);
        }
        BindOutcome::AlreadyRunning => panic!("stale socket must not count as alive"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}
