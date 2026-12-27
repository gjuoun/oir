//! Peer transcript files: path derivation and private append-only
//! opens (file 0600, directory 0700, no symlinks) split from job.rs.

use std::path::{Path, PathBuf};

/// Transcript path for a job: temp_dir/oir/peer-<job>-transcript.jsonl
/// (same root as subagent report files). The job id is reduced to safe
/// path characters before use.
#[must_use]
pub fn transcript_path_for(job_id: &str) -> PathBuf {
    let safe: String = job_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    std::env::temp_dir()
        .join("oir")
        .join(format!("peer-{safe}-transcript.jsonl"))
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
