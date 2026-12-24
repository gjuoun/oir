use std::path::PathBuf;

use crate::kernel::rules::Rules;
use crate::kernel::types::{Decision, PermissionMode};

use super::paths::canonical_path;

pub(super) const SENSITIVE_DIRS: &[&str] = &[
    ".ssh",
    ".aws",
    ".gnupg",
    ".config/gh",
    ".docker",
    ".kube",
    ".password-store",
    ".local/share/keyrings",
];

/// 权限检查上下文。
#[derive(Debug, Clone)]
pub struct GateCtx {
    pub cwd: PathBuf,
    pub home: PathBuf,
    pub mode: PermissionMode,
    pub rules: Rules,
    pub write_roots: Vec<PathBuf>,
    /// Resolved config dir (OIR-58): `OIR_CONFIG_DIR` / XDG / HOME, protected
    /// even when it lives outside `~/.config/oir`.
    pub config_dir: Option<PathBuf>,
}

impl GateCtx {
    /// 构造上下文：cwd/home 规范化，写根默认是 cwd。
    pub fn new(cwd: impl Into<PathBuf>, mode: PermissionMode) -> Self {
        let raw_cwd = cwd.into();
        let raw_cwd = if raw_cwd.is_absolute() {
            raw_cwd
        } else {
            std::env::current_dir()
                .map(|dir| dir.join(&raw_cwd))
                .unwrap_or(raw_cwd)
        };
        let raw_home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|home| !home.as_os_str().is_empty())
            .unwrap_or_else(|| raw_cwd.clone());
        let home = canonical_path(&raw_cwd, &raw_home, &raw_home);
        let cwd = canonical_path(&raw_cwd, &home, &raw_cwd);
        Self {
            write_roots: vec![cwd.clone()],
            cwd,
            home,
            mode,
            rules: Rules::default(),
            config_dir: None,
        }
    }

    /// Mark an explicit config directory as protected (from `OIR_CONFIG_DIR`).
    #[must_use]
    pub fn with_config_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.config_dir = Some(dir.into());
        self
    }

    /// Append configured write roots to the implicit cwd root (oi root
    /// scope: cwd + cfg.write_roots); relative roots resolve against cwd.
    #[must_use]
    pub fn with_write_roots(mut self, roots: &[PathBuf]) -> Self {
        for root in roots {
            let resolved = canonical_path(&self.cwd, &self.home, root);
            if !self.write_roots.contains(&resolved) {
                self.write_roots.push(resolved);
            }
        }
        self
    }
}

/// 模式对应的默认决策。
pub fn by_mode(mode: PermissionMode) -> Decision {
    match mode {
        PermissionMode::Yolo => Decision::Allow,
        PermissionMode::Auto => Decision::Review,
        PermissionMode::Ask | PermissionMode::ReadOnly => Decision::Ask,
    }
}
