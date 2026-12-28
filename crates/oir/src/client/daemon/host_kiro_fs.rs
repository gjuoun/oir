//! Filesystem safety helpers for the kiro workspace MCP config:
//! symlink/type/size/owner checks, private directory creation, and
//! atomic 0600 temporary-file + rename writes.

use std::io::{ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Largest existing `mcp.json` accepted (and read in full for backup).
pub(super) const MAX_MCP_BYTES: u64 = 1024 * 1024;

/// Existing config backup: original bytes plus permission bits.
pub(super) struct Existing {
    pub(super) bytes: Vec<u8>,
    pub(super) mode: u32,
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn current_uid() -> u32 {
    // SAFETY: geteuid takes no arguments, touches no memory and cannot fail.
    unsafe { libc::geteuid() }
}

#[cfg(unix)]
fn same_owner(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    meta.uid() == current_uid()
}

#[cfg(not(unix))]
fn same_owner(_meta: &std::fs::Metadata) -> bool {
    true
}

#[cfg(unix)]
fn mode_of(meta: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::MetadataExt as _;
    meta.mode() & 0o7777
}

#[cfg(not(unix))]
fn mode_of(_meta: &std::fs::Metadata) -> u32 {
    0o600
}

fn open_read_nofollow(path: &Path) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        // O_NOFOLLOW: never follow a symlink swapped in after the metadata
        // check. O_NONBLOCK: a FIFO must not hang the daemon before the
        // is_file() check rejects it.
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    opts.open(path)
}

fn check_regular_meta(meta: &std::fs::Metadata, path: &Path) -> Result<(), String> {
    if meta.file_type().is_symlink() {
        return Err(format!(
            "cannot install kiro MCP config {}: it is a symlink; refusing to follow it",
            path.display()
        ));
    }
    if !meta.is_file() {
        return Err(format!(
            "cannot install kiro MCP config {}: not a regular file",
            path.display()
        ));
    }
    if meta.len() > MAX_MCP_BYTES {
        return Err(format!(
            "cannot install kiro MCP config {}: file exceeds {MAX_MCP_BYTES} bytes",
            path.display()
        ));
    }
    if !same_owner(meta) {
        return Err(format!(
            "cannot install kiro MCP config {}: file is not owned by the current user",
            path.display()
        ));
    }
    Ok(())
}

/// Reads an existing regular `mcp.json` without following symlinks,
/// blocking on special files, or reading more than [MAX_MCP_BYTES].
pub(super) fn read_existing(path: &Path) -> Result<Option<Existing>, String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(format!(
                "cannot inspect kiro MCP config {}: {e}",
                path.display()
            ));
        }
    };
    check_regular_meta(&meta, path)?;
    let file = open_read_nofollow(path)
        .map_err(|e| format!("cannot open kiro MCP config {}: {e}", path.display()))?;
    let fmeta = file
        .metadata()
        .map_err(|e| format!("cannot inspect kiro MCP config {}: {e}", path.display()))?;
    check_regular_meta(&fmeta, path)?;
    let mut bytes = Vec::new();
    file.take(MAX_MCP_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read kiro MCP config {}: {e}", path.display()))?;
    if bytes.len() as u64 > MAX_MCP_BYTES {
        return Err(format!(
            "cannot install kiro MCP config {}: file exceeds {MAX_MCP_BYTES} bytes",
            path.display()
        ));
    }
    Ok(Some(Existing {
        bytes,
        mode: mode_of(&fmeta),
    }))
}

/// Rejects `.kiro` / `.kiro/settings` symlinks (and non-directories)
/// before any read or write resolves through them.
pub(super) fn check_parent_dirs(cwd: &Path) -> Result<(), String> {
    check_parent_dir(&cwd.join(".kiro"))?;
    check_parent_dir(&cwd.join(".kiro").join("settings"))
}

fn check_parent_dir(path: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(format!(
            "cannot install kiro MCP config: {} is a symlink; refusing to follow it",
            path.display()
        )),
        Ok(meta) if !meta.is_dir() => Err(format!(
            "cannot install kiro MCP config: {} exists but is not a directory",
            path.display()
        )),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!(
            "cannot inspect kiro MCP config directory {}: {e}",
            path.display()
        )),
    }
}

/// Creates one directory 0700 (refuses an existing symlink/non-dir).
pub(super) fn create_private_dir(path: &Path) -> Result<(), String> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            check_parent_dir(path)?;
            return Ok(());
        }
        Err(e) => {
            return Err(format!(
                "cannot create {} for kiro MCP config: {e}",
                path.display()
            ));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Atomic replace: write a sibling temp file (O_CREAT|O_EXCL|O_NOFOLLOW,
/// 0600) then rename over `path`; never truncates the original in place.
pub(super) fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().ok_or_else(|| {
        format!(
            "cannot write kiro MCP config {}: no parent directory",
            path.display()
        )
    })?;
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp: PathBuf = parent.join(format!(".mcp.json.tmp-{}-{seq}", std::process::id()));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = opts.open(&tmp).map_err(|e| {
        format!(
            "cannot create temporary kiro MCP config next to {}: {e}",
            path.display()
        )
    })?;
    let written = (|| -> std::io::Result<()> {
        file.write_all(bytes)?;
        file.flush()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            file.set_permissions(std::fs::Permissions::from_mode(mode))?;
        }
        #[cfg(not(unix))]
        let _ = mode;
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!(
            "cannot write kiro MCP config {}: {e}",
            path.display()
        ));
    }
    Ok(())
}

pub(super) fn real_dir(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
}

/// Removes the empty `.kiro/settings` and `.kiro` directories this run
/// created (never the ones that already existed, and never through a
/// directory swapped for a symlink).
pub(super) fn cleanup_dirs(path: &Path, settings_existed: bool, kiro_existed: bool) {
    let settings = path.parent();
    let kiro = settings.and_then(Path::parent);
    if !settings_existed
        && let Some(dir) = settings
        && kiro.is_some_and(real_dir)
    {
        let _ = std::fs::remove_dir(dir);
    }
    if !kiro_existed
        && let Some(dir) = kiro
        && real_dir(dir)
    {
        let _ = std::fs::remove_dir(dir);
    }
}
