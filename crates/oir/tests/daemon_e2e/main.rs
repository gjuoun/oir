//! Real-binary integration tests for daemon concurrency, crash recovery,
//! version mismatch restart, and mid-stream daemon death (OIR-71).

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]

mod curl_e2e;
mod http_e2e;
mod support;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use oir::client::daemon::proto::{ErrorKind, Line, encode_line};

use support::{MockMode, MockSse, TempTree, run_oir, spawn_oir};

fn pid_alive(pid: i32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .is_ok_and(|s| s.success())
}

fn kill9(pid: i32) {
    let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
}

fn stdout_of(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_of(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn daemon_concurrent_first_calls_produce_single_daemon() {
    let tree = TempTree::new("concurrent");
    let mock = MockSse::start(MockMode::Normal(Duration::from_millis(500)));
    tree.write_config(mock.port);
    let child_a = spawn_oir(&tree, &["-p", "one"]);
    let child_b = spawn_oir(&tree, &["-p", "two"]);
    let out_a = child_a.wait_with_output().expect("wait a");
    let out_b = child_b.wait_with_output().expect("wait b");
    assert!(
        out_a.status.success() && out_b.status.success(),
        "a={:?}/{} b={:?}/{}",
        out_a.status,
        stderr_of(&out_a),
        out_b.status,
        stderr_of(&out_b)
    );
    assert!(
        stdout_of(&out_a).contains("e2e-ok"),
        "{}",
        stdout_of(&out_a)
    );
    assert!(
        stdout_of(&out_b).contains("e2e-ok"),
        "{}",
        stdout_of(&out_b)
    );
    let pid = tree.daemon_pid().expect("daemon pid file");
    assert!(pid_alive(pid), "daemon pid {pid} must be alive");
    let log = tree.log_text();
    let starts = log.matches("daemon starting").count();
    assert_eq!(starts, 1, "expected exactly one daemon spawn; log:\n{log}");
}

#[test]
fn daemon_kill_9_stale_socket_is_replaced() {
    let tree = TempTree::new("crash");
    let mock = MockSse::start(MockMode::Normal(Duration::from_millis(0)));
    tree.write_config(mock.port);
    let first = run_oir(&tree, &["-p", "hi"]);
    assert!(
        first.status.success(),
        "first failed: {}",
        stderr_of(&first)
    );
    let pid1 = tree.daemon_pid().expect("pid1");
    kill9(pid1);
    thread::sleep(Duration::from_millis(200));
    assert!(
        tree.cfg().join("daemon.sock").exists(),
        "kill -9 should leave a stale socket"
    );
    let second = run_oir(&tree, &["-p", "hi"]);
    assert!(
        second.status.success(),
        "second failed: {}",
        stderr_of(&second)
    );
    assert!(stdout_of(&second).contains("e2e-ok"));
    let pid2 = tree.daemon_pid().expect("pid2");
    assert_ne!(pid1, pid2, "stale daemon must be replaced");
    assert!(pid_alive(pid2), "new daemon must be alive");
    let starts = tree.log_text().matches("daemon starting").count();
    assert_eq!(starts, 2, "log: {}", tree.log_text());
}

#[test]
fn daemon_version_mismatch_restarts_and_retries_once() {
    let tree = TempTree::new("mismatch");
    let mock = MockSse::start(MockMode::Normal(Duration::from_millis(0)));
    tree.write_config(mock.port);
    let sock = tree.cfg().join("daemon.sock");
    let listener = UnixListener::bind(&sock).expect("fake daemon bind");
    let sock_for_fake = sock.clone();
    let fake = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("fake accept");
        let mut reader = BufReader::new(stream.try_clone().expect("clone"));
        let mut req = String::new();
        reader.read_line(&mut req).expect("fake read request");
        assert!(!req.trim().is_empty(), "client request line");
        let line = Line::Error {
            kind: ErrorKind::VersionMismatch,
            message: "daemon version 0.0.0-fake does not match client version".to_owned(),
        };
        let encoded = encode_line(&line).expect("encode mismatch");
        stream
            .write_all(encoded.as_bytes())
            .expect("write mismatch");
        stream.write_all(b"\n").expect("newline");
        stream.flush().expect("flush");
        drop(listener);
        let _ = std::fs::remove_file(&sock_for_fake);
    });
    let output = run_oir(&tree, &["-p", "hi"]);
    fake.join().expect("fake daemon thread");
    assert!(
        output.status.success(),
        "retry after mismatch failed: {} / {}",
        stdout_of(&output),
        stderr_of(&output)
    );
    assert!(
        stdout_of(&output).contains("e2e-ok"),
        "{}",
        stdout_of(&output)
    );
    let pid = tree.daemon_pid().expect("real daemon respawned");
    assert!(pid_alive(pid));
    assert!(mock.requests.load(Ordering::SeqCst) >= 1);
}

#[test]
fn daemon_killed_mid_stream_reports_connection_lost() {
    let tree = TempTree::new("midstream");
    let mock = MockSse::start(MockMode::HoldAfterDelta);
    tree.write_config(mock.port);
    let child = spawn_oir(&tree, &["-p", "hi"]);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut killed_pid = None;
    while Instant::now() < deadline {
        if mock.requests.load(Ordering::SeqCst) >= 1
            && let Some(pid) = tree.daemon_pid()
        {
            kill9(pid);
            killed_pid = Some(pid);
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        killed_pid.is_some(),
        "daemon never started / request never arrived"
    );
    let output = child.wait_with_output().expect("wait client");
    assert_eq!(output.status.code(), Some(1), "client must exit 1");
    let stderr = stderr_of(&output);
    assert!(
        stderr.contains("daemon connection lost"),
        "stderr missing connection lost: {stderr}"
    );
}
