//! Root-only system-prompt sections: `<cwd>` at the very end (the working
//! directory may change, so it stays out of the cached prefix).

use std::path::Path;

/// Render the root `<cwd>` section: the turn's working directory (absolute).
pub(crate) fn cwd_section(cwd: &str) -> String {
    format!("<cwd>\n{cwd}\n</cwd>")
}

/// Metadata fingerprint (path + len + mtime_ns) of one file; `missing` when absent.
pub(crate) fn meta_fp(path: &Path) -> String {
    let mut fp = String::new();
    let meta = std::fs::metadata(path).ok();
    super::project_context::push_meta_fp(&mut fp, path, meta.as_ref());
    fp
}
