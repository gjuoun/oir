use std::time::{SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;

use super::{StartOutcome, start, status, wait_gone};
use crate::client::daemon::client::shutdown;
use crate::client::daemon::paths::DaemonPaths;
use crate::client::daemon::proto::{self, Line, Request};

fn temp_paths(name: &str) -> DaemonPaths {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("oir-serve-{name}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    DaemonPaths::for_dir(&dir)
}

fn cleanup(paths: &DaemonPaths) {
    let _ = std::fs::remove_file(&paths.socket);
    let _ = std::fs::remove_file(&paths.pid);
    let _ = std::fs::remove_dir_all(&paths.dir);
}

#[tokio::test]
async fn serve_status_not_running_without_socket() {
    let paths = temp_paths("cold");
    let state = status(&paths).await;
    assert!(!state.running);
    assert_eq!(state.pid, None);
    cleanup(&paths);
}

#[tokio::test]
async fn serve_status_reports_running_and_pid() {
    let paths = temp_paths("running");
    std::fs::write(&paths.pid, "4242\n").unwrap();
    let listener = UnixListener::bind(&paths.socket).unwrap();
    let state = status(&paths).await;
    assert!(state.running);
    assert_eq!(state.pid, Some(4242));
    drop(listener);
    cleanup(&paths);
}

#[tokio::test]
async fn serve_status_not_running_on_stale_socket() {
    let paths = temp_paths("stale");
    {
        let _listener = UnixListener::bind(&paths.socket).unwrap();
    }
    assert!(paths.socket.exists(), "stale socket file remains");
    let state = status(&paths).await;
    assert!(!state.running);
    cleanup(&paths);
}

#[tokio::test]
async fn serve_start_reports_already_running() {
    let paths = temp_paths("already");
    std::fs::write(&paths.pid, "4242\n").unwrap();
    let _listener = UnixListener::bind(&paths.socket).unwrap();
    match start(&paths).await.unwrap() {
        StartOutcome::AlreadyRunning { pid } => assert_eq!(pid, Some(4242)),
        StartOutcome::Started { .. } => panic!("must not spawn when daemon listens"),
    }
    cleanup(&paths);
}

#[tokio::test]
async fn serve_shutdown_returns_none_when_not_running() {
    let paths = temp_paths("none");
    assert_eq!(shutdown(&paths).await.unwrap(), None);
    cleanup(&paths);
}

#[tokio::test]
async fn serve_shutdown_sends_request_and_waits_gone() {
    let paths = temp_paths("stop");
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
        assert_eq!(
            proto::decode_request(line.trim_end()).unwrap(),
            Request::Shutdown
        );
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
    assert!(!paths.socket.exists());
    assert!(!paths.pid.exists());
    cleanup(&paths);
}

#[tokio::test(start_paused = true)]
async fn serve_wait_gone_times_out_while_socket_listens() {
    let paths = temp_paths("waitgone");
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
    let err = wait_gone(&paths)
        .await
        .expect_err("listener keeps it alive");
    assert!(err.contains("did not stop"), "{err}");
    accept.abort();
    cleanup(&paths);
}
