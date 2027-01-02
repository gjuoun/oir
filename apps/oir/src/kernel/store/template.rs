//! Pre-built empty store image (schema v2): a fresh file open writes this
//! sparse image instead of running the DDL batch, then opens the same
//! first-flush transaction the DDL path used. The image is generated from
//! `SCHEMA` (same tables/indexes/rootpages, user_version 2,
//! application_id 18630, page_size 16384, WAL header); tests compare it
//! byte-for-byte (minus the SQLite version stamp), and in schema rows,
//! pragmas and seed rows, against a DDL-built reference database.
//!
//! Regenerate `schema_v2.z` after any `SCHEMA` edit with
//! `cargo test -p oir --lib regenerate_schema_v2_z -- --ignored`.
//!
//! Durability and concurrency: every call writes its own uniquely named
//! temp file, fsyncs it, then publishes it with a no-replace `hard_link`
//! (atomic: fails with `AlreadyExists` instead of replacing a file or
//! symlink that appeared after `is_fresh_target`), removes the temp name
//! and fsyncs the parent directory so the new directory entry survives
//! power loss. Filesystems that reject hard links (exFAT/FAT32, some
//! FUSE/SMB) surface as a named `StoreError::Io` ("hard links
//! unsupported on this filesystem"); there is no silent fallback to a
//! replacing rename. Parent-dir fsync is strict on unix and best-effort on
//! windows.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::StoreError;

/// zlib-compressed sparse image: `<file_size u32><runs u32>` then
/// `<offset u32><len u16><bytes>` per nonzero byte run.
const IMAGE: &[u8] = include_bytes!("schema_v2.z");

fn bad_image() -> StoreError {
    StoreError::Io(std::io::Error::other("invalid store schema image"))
}

fn u16_at(raw: &[u8], pos: &mut usize) -> Option<u16> {
    let end = pos.checked_add(2)?;
    let bytes: [u8; 2] = raw.get(*pos..end)?.try_into().ok()?;
    *pos = end;
    Some(u16::from_le_bytes(bytes))
}

fn u32_at(raw: &[u8], pos: &mut usize) -> Option<u32> {
    let end = pos.checked_add(4)?;
    let bytes: [u8; 4] = raw.get(*pos..end)?.try_into().ok()?;
    *pos = end;
    Some(u32::from_le_bytes(bytes))
}

/// Outcome of a [`materialize`] attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Published {
    /// The v2 image was linked at the target path.
    Created,
    /// The target appeared (or is a file/symlink) since `is_fresh_target`:
    /// nothing was written and the existing target is untouched.
    AlreadyExists,
}

/// True when `path` is missing or an existing empty regular file, i.e.
/// SQLite would create a fresh database there.
pub(super) fn is_fresh_target(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(meta) => meta.is_file() && meta.len() == 0,
        Err(_) => true,
    }
}

/// Writes the empty v2 image at `path` (sparse: only nonzero runs are
/// written), fsyncs it, publishes it without replacing anything already
/// at `path` and fsyncs the parent directory.
pub(super) fn materialize(path: &Path) -> Result<Published, StoreError> {
    let payload = miniz_oxide::inflate::decompress_to_vec_zlib(IMAGE).map_err(|_| bad_image())?;
    let mut pos = 0usize;
    let size = u32_at(&payload, &mut pos).ok_or_else(bad_image)?;
    let runs = u32_at(&payload, &mut pos).ok_or_else(bad_image)?;
    let tmp = temp_path(path);
    if let Err(err) = write_image(&tmp, &payload, &mut pos, size, runs) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    // No-replace publish: `hard_link` fails with `AlreadyExists` when
    // `path` exists (file or symlink), so a target created since
    // `is_fresh_target` is never replaced.
    match std::fs::hard_link(&tmp, path) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = std::fs::remove_file(&tmp);
            return Ok(Published::AlreadyExists);
        }
        Err(err) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(StoreError::Io(hard_link_err(err)));
        }
    }
    // Drop the temp name (the published link keeps the inode), then fsync
    // the parent directory so the directory entry is durable.
    let removed = std::fs::remove_file(&tmp);
    sync_parent(path)?;
    removed.map_err(StoreError::Io)?;
    Ok(Published::Created)
}

/// Keeps the no-replace failure loud, naming filesystems without hard links.
fn hard_link_err(err: std::io::Error) -> std::io::Error {
    #[cfg(unix)]
    if err
        .raw_os_error()
        .is_some_and(|c| [libc::EPERM, libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOSYS].contains(&c))
    {
        let msg = format!("hard links unsupported on this filesystem: {err}");
        return std::io::Error::new(err.kind(), msg);
    }
    err
}

/// Fsyncs the directory holding `path` after a publish; skipped when the
/// path has no parent directory. Strict on unix; best-effort on windows
/// (FlushFileBuffers needs a write handle, and a directory fsync failure
/// must never break a fresh open).
fn sync_parent(path: &Path) -> Result<(), StoreError> {
    let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(());
    };
    #[cfg(unix)]
    {
        std::fs::File::open(parent)
            .and_then(|file| file.sync_all())
            .map_err(StoreError::Io)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        // FILE_FLAG_BACKUP_SEMANTICS opens a directory handle.
        if let Ok(file) = std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(0x0200_0000)
            .open(parent)
        {
            let _ = file.sync_all();
        }
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = parent;
        Ok(())
    }
}

fn write_image(
    tmp: &Path,
    payload: &[u8],
    pos: &mut usize,
    size: u32,
    runs: u32,
) -> Result<(), StoreError> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp)
        .map_err(StoreError::Io)?;
    file.set_len(u64::from(size)).map_err(StoreError::Io)?;
    // One pwrite per 4 KiB block group instead of one per sparse run:
    // the zero gap inside a block is written explicitly, so the bytes
    // are identical and holes outside those blocks stay holes (block
    // allocation is unchanged: each written block already held a run).
    let plan = coalesce_runs(payload, pos, runs)?;
    for (offset, bytes) in &plan {
        write_at(&mut file, u64::from(*offset), bytes).map_err(StoreError::Io)?;
    }
    file.sync_all().map_err(StoreError::Io)
}

fn write_at(file: &mut std::fs::File, offset: u64, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt as _;
        file.write_all_at(bytes, offset)
    }
    #[cfg(not(unix))]
    {
        use std::io::{Seek as _, SeekFrom, Write as _};
        file.seek(SeekFrom::Start(offset))?;
        file.write_all(bytes)
    }
}

/// Unique per call within and across processes: pid + atomic sequence +
/// nanosecond stamp, so concurrent materialize calls never share a temp
/// file.
fn temp_path(path: &Path) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".{}.{}.{:08x}.tmp", std::process::id(), seq, nanos));
    PathBuf::from(name)
}
/// Groups the image's nonzero runs into one write buffer per 4 KiB
/// block: runs that land in the same block (offset / 4096 equal to the
/// block of the previous run's last byte) are merged with the zero gap
/// between them, so the file bytes and its hole/block layout are
/// identical to one write per run while syscalls drop (25 -> 22 for
/// `schema_v2.z`). Runs stay in payload order; a non-monotonic or
/// cross-block run starts a new buffer and is written at its offset.
pub(super) fn coalesce_runs(
    payload: &[u8],
    pos: &mut usize,
    runs: u32,
) -> Result<Vec<(u32, Vec<u8>)>, StoreError> {
    let mut plan: Vec<(u32, Vec<u8>)> = Vec::new();
    for _ in 0..runs {
        let offset = u32_at(payload, pos).ok_or_else(bad_image)?;
        let len = u16_at(payload, pos).ok_or_else(bad_image)?;
        let end = pos.checked_add(usize::from(len)).ok_or_else(bad_image)?;
        let bytes = payload.get(*pos..end).ok_or_else(bad_image)?;
        *pos = end;
        let mergeable = plan.last().is_some_and(|(start, buf)| {
            let cur = start.saturating_add(u32::try_from(buf.len()).unwrap_or(u32::MAX));
            !buf.is_empty() && offset >= cur && offset / 4096 == (cur - 1) / 4096
        });
        if mergeable {
            if let Some((start, buf)) = plan.last_mut() {
                let want = usize::try_from(offset - *start).unwrap_or(buf.len());
                buf.resize(want, 0);
                buf.extend_from_slice(bytes);
            }
        } else {
            plan.push((offset, bytes.to_vec()));
        }
    }
    Ok(plan)
}
#[cfg(test)]
mod tests {
    use super::coalesce_runs;

    /// Coalescing runs per 4 KiB block is a pure syscall reduction: the
    /// bytes written must equal one-write-per-run, runs are consumed once,
    /// and `schema_v2.z`'s 25 runs collapse to fewer writes.
    #[test]
    fn coalesced_runs_are_byte_identical() {
        const IMAGE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/kernel/store/schema_v2.z");
        let compressed = std::fs::read(IMAGE).unwrap();
        let payload = miniz_oxide::inflate::decompress_to_vec_zlib(&compressed).unwrap();
        let size = u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
        let runs = u32::from_le_bytes(payload[4..8].try_into().unwrap());
        let mut pos = 8usize;
        let mut reference = vec![0u8; size];
        for _ in 0..runs {
            let off = u32::from_le_bytes(payload[pos..pos + 4].try_into().unwrap()) as usize;
            let len = u16::from_le_bytes(payload[pos + 4..pos + 6].try_into().unwrap()) as usize;
            pos += 6;
            reference[off..off + len].copy_from_slice(&payload[pos..pos + len]);
            pos += len;
        }
        assert_eq!(pos, payload.len(), "reference decode consumes the payload");
        let mut pos = 8usize;
        let plan = coalesce_runs(&payload, &mut pos, runs).unwrap();
        assert_eq!(pos, payload.len(), "coalesce consumes each run once");
        let mut merged = vec![0u8; size];
        for (off, bytes) in &plan {
            let start = *off as usize;
            merged[start..start + bytes.len()].copy_from_slice(bytes);
        }
        assert_eq!(merged, reference, "coalesced writes are byte-identical");
        assert!(
            plan.len() < runs as usize,
            "runs merge per block: {} writes for {runs} runs",
            plan.len()
        );
        assert_eq!(plan.len(), 22, "schema_v2.z: 25 runs -> 22 block writes");
    }
}
