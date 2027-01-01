//! Real-binary e2e: a long foreground bash in one daemon session must not
//! block another session's model request (OIR-91).
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};
#[path = "e2e_support/mod.rs"]
mod support;
use support::sync::{SyncServer, SyncTree, base_command, read_request_sync, spawn_sync};
use support::{text_sse, tool_sse};
fn handle_conn(mut stream: TcpStream, a_served: &AtomicUsize) -> std::io::Result<()> {
    let req = read_request_sync(&mut stream);
    let body = req.split_once("\r\n\r\n").map_or("", |(_, b)| b);
    let is_a = body.contains("session-a");
    let is_result = body.contains("\"tool_call_id\"") || body.contains("\"role\":\"tool\"");
    let (payload, delay) = if is_result {
        (text_sse("done-a"), Duration::from_millis(0))
    } else if is_a {
        let args = serde_json::json!({"command": "printf a; sleep 5"});
        (
            tool_sse("call_sleep", "bash", &args, 3, 2),
            Duration::from_millis(500),
        )
    } else {
        (text_sse("fast-b"), Duration::from_millis(500))
    };
    thread::sleep(delay);
    let resp = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection:
    close\r\n\r\n{}",
        payload.len(),
        payload
    );
    stream.write_all(resp.as_bytes())?;
    stream.flush()?;
    if is_a && !is_result {
        a_served.fetch_add(1, Ordering::SeqCst);
    }
    Ok(())
}
#[test]
fn daemon_bash_does_not_block_other_session() {
    let tree = SyncTree::new("oir-nonblocking", "bash-block");
    let a_served = Arc::new(AtomicUsize::new(0));
    let served = a_served.clone();
    let mock = SyncServer::start(move |stream: TcpStream| {
        let _ = handle_conn(stream, &served);
    });
    tree.write_config(mock.port);
    let a = spawn_sync(&tree, &["-p", "session-a"]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while a_served.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < deadline, "mock never saw session A");
        thread::sleep(Duration::from_millis(10));
    }
    // Give the daemon a moment to receive A's tool call and start sleep 5.
    thread::sleep(Duration::from_millis(300));
    // serve status and a raw socket round-trip must answer while A sleeps.
    let status_started = Instant::now();
    let status = base_command(&tree, &["serve", "status"]).output().unwrap();
    let status_out = String::from_utf8_lossy(&status.stdout);
    assert!(status.status.success(), "serve status failed: {status_out}");
    let __a = status_out.contains("daemon running");
    assert!(__a, "status: {status_out}");
    let __a = status_started.elapsed() < Duration::from_secs(2);
    assert!(__a, "serve status blocked: {:?}", status_started.elapsed());
    let probe_started = Instant::now();
    let mut sock = UnixStream::connect(tree.cfg().join("daemon.sock")).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    sock.set_write_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    sock.write_all(b"not-json\n").unwrap();
    let mut reply = String::new();
    BufReader::new(sock).read_line(&mut reply).unwrap();
    assert!(reply.contains("invalid request"), "socket reply: {reply:?}");
    let __a = probe_started.elapsed() < Duration::from_secs(2);
    assert!(__a, "socket probe blocked: {:?}", probe_started.elapsed());
    let started = Instant::now();
    let b = base_command(&tree, &["-p", "session-b"]).output().unwrap();
    let elapsed = started.elapsed();
    let b_out = String::from_utf8_lossy(&b.stdout);
    let __h1 = b.status.success();
    assert!(
        __h1,
        "B failed: {b_out} / {}",
        String::from_utf8_lossy(&b.stderr)
    );
    assert!(b_out.contains("fast-b"), "B output: {b_out}");
    let __a = elapsed < Duration::from_secs(2);
    assert!(__a, "B blocked behind A's bash: {elapsed:?}");
    let a_out = a.wait_with_output().unwrap();
    let a_text = String::from_utf8_lossy(&a_out.stdout);
    let __h4 = a_out.status.success();
    assert!(
        __h4,
        "A failed: {a_text} / {}",
        String::from_utf8_lossy(&a_out.stderr)
    );
    assert!(a_text.contains("done-a"), "A output: {a_text}");
}
