//! Peer transcript files: path derivation and private append-only
//! opens (file 0600, directory 0700, no symlinks) split from job.rs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::kernel::config::config_dir_from;

/// Cap for one harness stderr log; a larger log is truncated to zero
/// at the next spawn so long-lived resumed sessions cannot grow it
/// without bound.
pub(super) const MAX_STDERR_LOG_BYTES: u64 = 1024 * 1024;

/// Drop C0/DEL/C1 control characters (ESC, CR, BEL, NUL…) from text
/// that came from an external harness so it cannot rewrite the
/// terminal; newlines and tabs survive.
pub(super) fn clean_controls(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect()
}

fn transcript_file(job_id: &str) -> String {
    let safe: String = job_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    format!("peer-{safe}-transcript.jsonl")
}

/// Transcript path under an explicit config dir:
/// `<config dir>/transcripts/peer-<job>-transcript.jsonl` (pure,
/// for tests injecting the config dir without touching env).
#[must_use]
pub fn transcript_path_in(config_dir: &Path, job_id: &str) -> PathBuf {
    config_dir.join("transcripts").join(transcript_file(job_id))
}

/// Transcript path from an explicit env map: config dir
/// `transcripts/` (same resolution as daemon paths), falling back to
/// the legacy temp_dir/oir root when no config dir resolves. The job
/// id is reduced to safe path characters before use.
#[must_use]
pub fn transcript_path_from(env: &BTreeMap<String, String>, job_id: &str) -> PathBuf {
    match config_dir_from(env) {
        Some(dir) => transcript_path_in(&dir, job_id),
        None => std::env::temp_dir()
            .join("oir")
            .join(transcript_file(job_id)),
    }
}

/// Transcript path for a job, resolved from the process env.
#[must_use]
pub fn transcript_path_for(job_id: &str) -> PathBuf {
    #[cfg(test)]
    if let Some(dir) = test_root() {
        return transcript_path_in(&dir, job_id);
    }
    transcript_path_from(&std::env::vars().collect(), job_id)
}

/// Test-only override root: job-level tests inject a private temp dir
/// (drop-cleaned) so no test ever writes into the host's
/// `$HOME/.oir/profile/<profile>/transcripts/`.
#[cfg(test)]
static TEST_ROOT: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

#[cfg(test)]
fn test_root() -> Option<PathBuf> {
    TEST_ROOT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// Install or clear the test transcript root. Callers hold the peer
/// job test gate so concurrent tests cannot observe another's root.
#[cfg(test)]
pub(crate) fn set_test_transcript_root(dir: Option<PathBuf>) {
    *TEST_ROOT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = dir;
}

/// Open a private append-only transcript file: the parent must be a
/// real directory owned by this user (created 0700 if missing), the
/// file is opened with O_NOFOLLOW and must be a regular file owned by
/// this user, then tightened to 0600. None when any check fails.
pub(super) fn open_private_append(path: &Path) -> Option<std::fs::File> {
    open_private(path)
}

#[cfg(unix)]
fn open_private(path: &Path) -> Option<std::fs::File> {
    use std::os::unix::fs::{
        DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _,
    };
    let parent = path.parent()?;
    let mut builder = std::fs::DirBuilder::new();
    builder.mode(0o700);
    // Recursive: the config dir (transcripts parent) is only
    // guaranteed by the daemon on its own paths; a missing one is
    // built here rather than silently dropping the transcript.
    builder.recursive(true);
    if let Err(e) = builder.create(parent)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return None;
    }
    let pmeta = std::fs::symlink_metadata(parent).ok()?;
    if !pmeta.is_dir() || pmeta.uid() != current_uid() {
        return None;
    }
    let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true)
        .append(true)
        .mode(0o600)
        // O_NONBLOCK: a pre-existing FIFO must not hang the open; the
        // is_file() check below rejects it right after.
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = opts.open(path).ok()?;
    let fmeta = file.metadata().ok()?;
    if !fmeta.is_file() || fmeta.uid() != current_uid() {
        return None;
    }
    let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    Some(file)
}

#[cfg(not(unix))]
fn open_private(path: &Path) -> Option<std::fs::File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ok()?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    opts.open(path).ok()
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn current_uid() -> u32 {
    // SAFETY: geteuid takes no arguments, touches no memory and cannot
    // fail; it only returns the caller's effective user id.
    unsafe { libc::geteuid() }
}

/// Harness stderr log path derived from a transcript path:
/// `peer-<job>-transcript.jsonl` -> `peer-<job>-stderr.log`.
pub(super) fn stderr_path_for(transcript: &Path) -> PathBuf {
    let name = transcript.file_name().map_or_else(
        || "peer-transcript.jsonl".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    let stem = name
        .strip_suffix("-transcript.jsonl")
        .or_else(|| name.strip_suffix(".transcript.jsonl"))
        .or_else(|| name.strip_suffix(".jsonl"))
        .unwrap_or(&name);
    let file = format!("{stem}-stderr.log");
    match transcript.parent() {
        Some(parent) => parent.join(file),
        None => PathBuf::from(file),
    }
}

/// Opens the stderr log read-only with the same private-parent,
/// no-symlink, regular-file and owner checks as the append path.
#[cfg(unix)]
fn open_read_private(path: &Path) -> Option<std::fs::File> {
    use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
    let parent = path.parent()?;
    let pmeta = std::fs::symlink_metadata(parent).ok()?;
    if !pmeta.is_dir() || pmeta.uid() != current_uid() {
        return None;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = opts.open(path).ok()?;
    let fmeta = file.metadata().ok()?;
    if !fmeta.is_file() || fmeta.uid() != current_uid() {
        return None;
    }
    Some(file)
}

#[cfg(not(unix))]
fn open_read_private(path: &Path) -> Option<std::fs::File> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    Some(file)
}

/// Note appended to request errors: the last stderr lines of the
/// harness log written after `offset` (bounded, at most 4096 bytes),
/// so spawn/handshake failures (bad flags, expired login) are
/// diagnosable from the error alone without leaking stale lines from
/// earlier resume runs. Empty when no log path is set or the log has
/// no new content.
pub(super) fn stderr_tail_note(path: Option<&Path>, offset: u64) -> String {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let Some(path) = path else {
        return String::new();
    };
    let Some(mut file) = open_read_private(path) else {
        return String::new();
    };
    let len = file.metadata().map_or(0, |m| m.len());
    if len <= offset {
        return String::new();
    }
    let start = len.saturating_sub(4096).max(offset);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return String::new();
    }
    let mut buf = Vec::new();
    let mut limited = file.take(4096);
    if limited.read_to_end(&mut buf).is_err() {
        return String::new();
    }
    let text = clean_controls(&String::from_utf8_lossy(&buf));
    let mut lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if start > offset && lines.len() > 1 {
        lines.remove(0);
    }
    let tail = lines
        .iter()
        .rev()
        .take(5)
        .rev()
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    let tail = tail.trim();
    if tail.is_empty() {
        return String::new();
    }
    let tail: String = tail
        .chars()
        .rev()
        .take(1000)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!(" (harness stderr {} tail:\n{tail})", path.display())
}
