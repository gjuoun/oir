//! Root-only system-prompt sections: `<rules>` right after the base preamble
//! and `<cwd>` at the very end (the working directory may change, so it stays
//! out of the cached prefix).

use std::collections::BTreeMap;
use std::path::Path;
use std::time::UNIX_EPOCH;

use super::project_context::{CANDIDATES, resolve_abs};

/// Five rules (own wording): batch independent calls with Promise.all,
/// verify narrowly and gate once, run long commands in the background,
/// concise replies, show every file path read or changed.
pub(crate) const RULES: &str = "- Run codemode to batch independent calls with Promise.all, chain dependent steps, and filter large output — one script per turn instead of many small calls.
- Verify narrowly, gate once: while iterating run only the targeted tests or checks for what you changed; run the repo's full gate (e.g. `bash scripts/check.sh`, or a single stage like `bash scripts/check.sh test`) once at the end, not after every edit, and do not re-run a check whose inputs did not change.
- Long commands run in the background: launch anything that may exceed ~20 s (test suites, builds, clippy, gates) with `background: true` at once — the blocking limit is 30 s — and do other useful work or end your turn; never sleep-wait and never poll a running job, its completion arrives as a `&lt;bash-result&gt;` carrying the output tail.
- Answer concisely.
- Show the path of every file you read or change.";

/// Render the root `<cwd>` section: the turn's working directory (absolute).
pub(crate) fn cwd_section(cwd: &str) -> String {
    format!("<cwd>\n{cwd}\n</cwd>")
}

/// Render the root `<rules>` section.
pub(crate) fn rules_section() -> String {
    format!("<rules>\n{RULES}\n</rules>")
}

/// Metadata fingerprint (path + len + mtime_ns) of every context-file
/// candidate in the global config dir and from cwd up to the filesystem
/// root. Editing AGENTS.md / CLAUDE.md therefore misses the daemon's
/// cached bundle exactly like an edited config.json does.
pub(crate) fn context_fingerprint(cwd: &Path, env: &BTreeMap<String, String>) -> String {
    let mut fp = String::new();
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Some(agent_dir) = crate::kernel::config::config_dir_from(env) {
        dirs.push(resolve_abs(&agent_dir));
    }
    let mut current = resolve_abs(cwd);
    loop {
        dirs.push(current.clone());
        let Some(parent) = current.parent() else {
            break;
        };
        if parent == current {
            break;
        }
        current = parent.to_path_buf();
    }
    for dir in dirs {
        for name in CANDIDATES {
            fp.push_str(&meta_fp(&dir.join(name)));
        }
    }
    fp
}

fn meta_fp(path: &Path) -> String {
    match std::fs::metadata(path) {
        Ok(m) => {
            let ns = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            format!("{}:{}:{};", path.display(), m.len(), ns)
        }
        Err(_) => format!("{}:missing;", path.display()),
    }
}
