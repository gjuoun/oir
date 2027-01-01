use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// Leading bytes read to sniff an image/binary file.
const BINARY_PROBE: usize = 8192;

/// Resolve `p` under `cwd` and stat it (shared "cannot read" wording).
pub(crate) fn stat_path(cwd: &Path, p: &str) -> Result<(PathBuf, std::fs::Metadata), String> {
    let abs = resolve_path(cwd, p);
    let meta = std::fs::metadata(&abs).map_err(|err| format!("cannot read {p}: {err}"))?;
    Ok((abs, meta))
}

/// Open `abs` and read the leading binary probe bytes.
pub(crate) fn open_probe(abs: &Path, p: &str) -> Result<(std::fs::File, Vec<u8>), String> {
    let mut file = std::fs::File::open(abs).map_err(|err| format!("cannot read {p}: {err}"))?;
    let mut probe = [0u8; BINARY_PROBE];
    let mut probe_len = 0usize;
    while probe_len < probe.len() {
        match std::io::Read::read(&mut file, &mut probe[probe_len..]) {
            Ok(0) => break,
            Ok(n) => probe_len += n,
            Err(err) => return Err(format!("cannot read {p}: {err}")),
        }
    }
    Ok((file, probe[..probe_len].to_vec()))
}

/// Resolves a tool path the way oi's `gate.canonicalPath` does: an empty path
/// means `.`, `~/` expands against `HOME`, relative paths join `cwd`, dot
/// segments are cleaned lexically, then the longest existing ancestor is
/// canonicalized (symlinks resolved) and the missing tail re-appended.
pub(crate) fn resolve_path(cwd: &Path, input: &str) -> PathBuf {
    let p = if input.is_empty() { "." } else { input };
    let raw = if let Some(rest) = p.strip_prefix("~/") {
        match std::env::var_os("HOME") {
            Some(home) if !home.is_empty() => PathBuf::from(home).join(rest),
            _ => cwd.join(p),
        }
    } else if Path::new(p).is_absolute() {
        PathBuf::from(p)
    } else {
        cwd.join(p)
    };
    canonicalize_longest(&lexical_clean(&raw))
}

fn lexical_clean(path: &Path) -> PathBuf {
    let mut root = PathBuf::new();
    let mut parts: Vec<OsString> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(prefix) => root.push(prefix.as_os_str()),
            Component::RootDir => root.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(part) => parts.push(part.to_os_string()),
        }
    }
    let mut out = root;
    for part in parts {
        out.push(part);
    }
    out
}

fn canonicalize_longest(clean: &Path) -> PathBuf {
    let mut head = clean.to_path_buf();
    let mut tail: Vec<OsString> = Vec::new();
    loop {
        if let Ok(resolved) = std::fs::canonicalize(&head) {
            let mut out = resolved;
            for part in tail.iter().rev() {
                out.push(part);
            }
            return out;
        }
        let Some(name) = head.file_name() else {
            return clean.to_path_buf();
        };
        tail.push(name.to_os_string());
        let Some(parent) = head.parent() else {
            return clean.to_path_buf();
        };
        if parent == head {
            return clean.to_path_buf();
        }
        head = parent.to_path_buf();
    }
}
