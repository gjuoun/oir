use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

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
