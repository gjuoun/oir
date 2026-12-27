//! `<layerfs>` root system-prompt section (config `experimental_layerfs`):
//! a pointer + recommended workflow when a LayerFS release (binary and
//! skill doc) is on PATH, an installation hint otherwise.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::kernel::config::Config;

/// Skill file inside a LayerFS release directory (`<release>/skills/...`).
const SKILL: &str = "skills/develop-in-layerfs/SKILL.md";
/// Official installer command (LayerFS install guide).
const INSTALL: &str =
    "curl -fsSL https://raw.githubusercontent.com/Ephemeral-AI-Lab/layerfs/main/install.sh | sh";
const GUIDE: &str = "https://github.com/Ephemeral-AI-Lab/layerfs/blob/main/docs/install/README.md";

/// Daemon seam: the `<layerfs>` section for a turn when the config enables
/// `experimental_layerfs` (PATH from the daemon env, caller `oir_<session id>`).
pub(crate) fn config_section(
    cfg: &Config,
    env: &BTreeMap<String, String>,
    session_id: &str,
) -> Option<Arc<str>> {
    cfg.experimental_layerfs
        .then(|| Arc::from(section(env.get("PATH").map(String::as_str), session_id)))
}

/// Renders the `<layerfs>` section for a root system prompt from a PATH
/// value (the daemon's process env) and the session id (the caller label).
pub(crate) fn section(path_env: Option<&str>, session_id: &str) -> String {
    match skill_path(path_env) {
        Some(skill) => installed(&skill.display().to_string(), session_id),
        None => missing(),
    }
}

fn installed(skill: &str, session_id: &str) -> String {
    format!(
        "<layerfs>\n\
LayerFS is installed (`layerfs` on PATH). Read its documentation before using it: {skill} \
(its references/ sit beside it). Per-command help: `layerfs help <family> <call>`.\n\
LayerFS and git worktrees are mutually exclusive: when you work in LayerFS, do not use git worktrees.\n\
\n\
Recommended workflow for a task in a LayerFS project — follow it instead of improvising:\n\
1. Fork a task branch from main: `layerfs branch fork --caller <caller> <project> <task> main`\n\
2. Edit: `layerfs file read|grep|edit|write --caller <caller> …` (each write is a Commit), or mount the branch and edit files in the mount.\n\
3. Build and test: `layerfs workspace mount --caller <caller> <project> <task> --host` → `layerfs workspace exec --caller <caller> host:<task> '<cmd>'` → `layerfs workspace unmount --caller <caller> host:<task>`\n\
4. Deliver: `layerfs workspace commit --caller <caller> host:<task> -m '…'` → `layerfs branch publish --caller <caller> <project> <task>`\n\
5. Clean up: unmount the workspace, `layerfs branch remove --caller <caller> <project> <task>`\n\
\n\
<caller> is `oir_<session id>`; for this session: `oir_{session_id}`.\n\
</layerfs>"
    )
}

fn missing() -> String {
    format!(
        "<layerfs>\n\
LayerFS is not installed (`layerfs` is not on PATH). Tell the user to install it: `{INSTALL}` \
(guide: {GUIDE}).\n\
</layerfs>"
    )
}

/// Resolves the LayerFS skill doc through the first `layerfs` executable on
/// PATH: `<dir>/layerfs` → symlink target → `<release>/bin/layerfs` →
/// `<release>/skills/develop-in-layerfs/SKILL.md`.
fn skill_path(path_env: Option<&str>) -> Option<PathBuf> {
    let path_env = path_env?;
    for dir in std::env::split_paths(path_env) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        for name in exe_names() {
            let candidate = dir.join(name);
            if !is_executable(&candidate) {
                continue;
            }
            let resolved = std::fs::canonicalize(&candidate).unwrap_or(candidate);
            let Some(release) = resolved.parent().and_then(Path::parent) else {
                continue;
            };
            let skill = release.join(SKILL);
            if skill.is_file() {
                return Some(skill);
            }
        }
    }
    None
}

fn exe_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["layerfs.exe", "layerfs"]
    } else {
        &["layerfs"]
    }
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}
