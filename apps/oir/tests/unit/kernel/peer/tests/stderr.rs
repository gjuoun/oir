//! stderr log hardening tests: bounded tail reads, spawn offset,
use super::super::acp::AcpConn;
use super::super::transcript::{stderr_tail_note, transcript_path_from, transcript_path_in};
use crate::kernel::mcp::tests::fixtures::TempDir;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
#[cfg(unix)]
use std::time::{Duration, Instant};
#[test]
fn transcript_path_in_uses_injected_config_dir() {
    let dir = Path::new("/tmp/injected-config");
    let path = transcript_path_in(dir, "s_abc-1");
    let __a = &path;
    let __b = &dir
        .join("transcripts")
        .join("peer-s_abc-1-transcript.jsonl");
    assert_eq!(__a, __b);
    assert_eq!(path.parent().and_then(Path::parent), Some(dir));
    // Unsafe job-id characters are dropped from the file name.
    let path = transcript_path_in(dir, "a/b c.d");
    let __h1 = path.file_name().expect("name");
    assert_eq!(__h1, "peer-abcd-transcript.jsonl");
    let env = BTreeMap::from([("OIR_CONFIG_DIR".to_owned(), "/cfg/oir".to_owned())]);
    let __h2 = transcript_path_from(&env, "s_cfg");
    assert_eq!(
        __h2,
        Path::new("/cfg/oir")
            .join("transcripts")
            .join("peer-s_cfg-transcript.jsonl")
    );
    // No config dir resolves: fall back to the legacy temp_dir/oir root.
    let fallback = transcript_path_from(&BTreeMap::new(), "s_fb");
    assert_eq!(
        fallback,
        std::env::temp_dir()
            .join("oir")
            .join("peer-s_fb-transcript.jsonl")
    );
}
#[cfg(unix)]
#[test]
fn open_private_append_creates_nested_transcript_dirs() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = TempDir::new("nested");
    let __c1 = dir.path().join("cfg");
    let __c2 = __c1.join("transcripts");
    let path = __c2.join("peer-s_nest-transcript.jsonl");
    let file = super::super::job::open_private_append(&path).expect("open nested");
    drop(file);
    assert!(path.is_file(), "{}", path.display());
    let parent = path.parent().expect("parent");
    let mode = std::fs::metadata(parent).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
}
#[test]
fn stderr_tail_note_takes_last_five_lines_and_respects_offset() {
    let dir = TempDir::new("tail");
    let path = dir.file("peer-stderr.log");
    std::fs::write(&path, "L1\nL2\nL3\nL4\nL5\nL6\nL7\nL8\n").unwrap();
    let note = stderr_tail_note(Some(&path), 0);
    assert!(note.contains("L8"), "{note}");
    assert!(note.contains("L4"), "{note}");
    assert!(!note.contains("L3"), "{note}");
    std::fs::write(&path, "OLD-1\nOLD-2\n").unwrap();
    let old_offset = std::fs::metadata(&path).unwrap().len();
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    writeln!(file, "NEW-1\nNEW-2").unwrap();
    file.flush().unwrap();
    let end = std::fs::metadata(&path).unwrap().len();
    let note = stderr_tail_note(Some(&path), old_offset);
    assert!(note.contains("NEW-1"), "{note}");
    assert!(note.contains("NEW-2"), "{note}");
    assert!(!note.contains("OLD-1"), "{note}");
    // Offset at EOF yields nothing.
    assert_eq!(stderr_tail_note(Some(&path), end), "");
    assert_eq!(stderr_tail_note(None, 0), "");
    assert_eq!(stderr_tail_note(Some(&dir.file("missing.log")), 0), "");
    let dir = TempDir::new("controls");
    let path = dir.file("ctl.log");
    std::fs::write(&path, "real-1\n\u{1b}\n\u{0}\n\u{0}   \u{0}\nreal-2\n").unwrap();
    let note = stderr_tail_note(Some(&path), 0);
    assert!(note.contains("real-1"), "{note}");
    assert!(note.contains("real-2"), "{note}");
    assert!(!note.contains('\u{1b}'), "{note}");
    assert!(!note.contains('\u{0}'), "{note}");
    let dir = TempDir::new("bound");
    let path = dir.file("long.log");
    std::fs::write(&path, format!("{}\n", "A".repeat(10_000))).unwrap();
    let note = stderr_tail_note(Some(&path), 0);
    assert!(note.chars().count() < 1200, "{}", note.chars().count());
    assert!(!note.contains(&"A".repeat(1001)));
    let utf8 = dir.file("utf8.log");
    std::fs::write(&utf8, "\u{4f60}\u{597d}\u{4e16}\u{754c}\n".repeat(2000)).unwrap();
    let note = stderr_tail_note(Some(&utf8), 0);
    assert!(note.contains("\u{4f60}\u{597d}"), "{note}");
    assert!(note.chars().count() < 1200);
    #[cfg(unix)]
    {
        let dir = TempDir::new("special");
        let secret = dir.file("secret.txt");
        std::fs::write(&secret, "TOPSECRET-CONTENT\n").unwrap();
        let link = dir.file("link.log");
        std::os::unix::fs::symlink(&secret, &link).unwrap();
        let note = stderr_tail_note(Some(&link), 0);
        assert!(note.is_empty(), "symlink must not be read: {note}");
        let fifo = dir.file("pipe.log");
        let status = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("mkfifo");
        assert!(status.success());
        let started = Instant::now();
        let note = stderr_tail_note(Some(&fifo), 0);
        assert!(note.is_empty(), "FIFO must not be read: {note}");
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
#[cfg(unix)]
#[tokio::test]
async fn spawn_ignores_unsafe_stderr_path() {
    let dir = TempDir::new("spawn");
    let secret = dir.file("secret.txt");
    std::fs::write(&secret, "SECRET\n").unwrap();
    let link = dir.file("stderr.log");
    std::os::unix::fs::symlink(&secret, &link).unwrap();
    let command = vec!["/bin/sh".to_owned(), "-c".to_owned(), "exit 0".to_owned()];
    let conn = AcpConn::spawn(&command, &BTreeMap::new(), dir.path(), Some(&link)).unwrap();
    assert!(conn.inner.stderr_path.is_none());
    conn.kill_child();
    let fifo = dir.file("fifo.log");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .is_ok_and(|s| s.success())
    );
    let conn = AcpConn::spawn(&command, &BTreeMap::new(), dir.path(), Some(&fifo)).unwrap();
    assert!(conn.inner.stderr_path.is_none());
    conn.kill_child();
    let dir = TempDir::new("timeout");
    let stderr = dir.file("peer-stderr.log");
    let command = vec![
        "/bin/sh".to_owned(),
        "-c".to_owned(),
        "printf 'boom-stderr\\n' >&2; sleep 30".to_owned(),
    ];
    let conn = AcpConn::spawn(&command, &BTreeMap::new(), dir.path(), Some(&stderr)).unwrap();
    let meta = loop {
        if let Ok(meta) = std::fs::metadata(&stderr)
            && meta.len() > 0
        {
            break meta;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    }
    let err = conn
        .request_with_timeout("initialize", json!({}), Duration::from_millis(150))
        .await
        .unwrap_err();
    assert!(err.contains("timed out"), "{err}");
    assert!(err.contains("boom-stderr"), "{err}");
    conn.kill_child();
}
