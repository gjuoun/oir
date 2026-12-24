use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use super::ctx::SENSITIVE_DIRS;

/// 规范化路径：展开 `~/`、相对 cwd，并解析最长存在前缀的 realpath。
pub fn canonical_path(cwd: &Path, home: &Path, p: impl AsRef<Path>) -> PathBuf {
    let p = p.as_ref();
    let base_cwd = if cwd.is_absolute() {
        cwd.to_path_buf()
    } else {
        std::env::current_dir().map_or_else(|_| cwd.to_path_buf(), |dir| dir.join(cwd))
    };
    let base_home = if home.is_absolute() {
        home.to_path_buf()
    } else {
        base_cwd.join(home)
    };
    let raw = p.to_string_lossy();
    let candidate = if p.as_os_str().is_empty() {
        base_cwd.join(".")
    } else if let Some(rest) = raw.strip_prefix("~/") {
        base_home.join(rest)
    } else if raw == "~" {
        base_home.clone()
    } else if p.is_absolute() {
        p.to_path_buf()
    } else {
        base_cwd.join(p)
    };
    let clean = normalize_lexical(&candidate);
    resolve_longest_existing_prefix(clean)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
        }
    }
    out
}

fn resolve_longest_existing_prefix(path: PathBuf) -> PathBuf {
    if let Ok(resolved) = std::fs::canonicalize(&path) {
        return resolved;
    }
    let original = path.clone();
    let mut head = path;
    let mut tail: Vec<OsString> = Vec::new();
    loop {
        let Some(name) = head.file_name().map(std::ffi::OsStr::to_os_string) else {
            return original;
        };
        let Some(parent) = head.parent().map(Path::to_path_buf) else {
            return original;
        };
        if parent == head {
            return original;
        }
        tail.push(name);
        head = parent;
        if let Ok(resolved) = std::fs::canonicalize(&head) {
            let mut out = resolved;
            for part in tail.iter().rev() {
                out.push(part);
            }
            return out;
        }
    }
}

/// `p` 是否等于 `root` 或位于其下；macOS/Windows 大小写不敏感，容忍尾随分隔符。
pub fn has_path_prefix(p: &Path, root: &Path) -> bool {
    if root.as_os_str().is_empty() {
        return false;
    }
    let p_components: Vec<Component<'_>> = p.components().collect();
    let root_components: Vec<Component<'_>> = root.components().collect();
    if root_components.len() > p_components.len() {
        return false;
    }
    let case_insensitive = cfg!(any(target_os = "macos", target_os = "windows"));
    root_components
        .iter()
        .zip(p_components.iter())
        .all(|(root_part, p_part)| component_eq(*root_part, *p_part, case_insensitive))
}

fn component_eq(a: Component<'_>, b: Component<'_>, case_insensitive: bool) -> bool {
    let a = a.as_os_str().to_string_lossy();
    let b = b.as_os_str().to_string_lossy();
    if case_insensitive {
        a.eq_ignore_ascii_case(&b)
    } else {
        a == b
    }
}

/// 凭证存储及其密钥文件永远不可读写，yolo 模式也不例外。
pub fn is_sensitive(home: &Path, abs: &Path) -> bool {
    if !home.as_os_str().is_empty() {
        for dir in SENSITIVE_DIRS {
            if has_path_prefix(abs, &home.join(dir)) {
                return true;
            }
        }
    }
    let Some(base) = abs.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if base == "id_rsa" || base == "id_ed25519" {
        return true;
    }
    base.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("pem"))
        && abs.to_string_lossy().contains("private")
}

/// 修改会改变 oi / oir、git 或 shell 行为的文件：auto 模式即使在写根内也要 Review。
/// 用户配置目录（`OIR_CONFIG_DIR`）另由 `GateCtx::config_dir` 判断。
pub fn is_protected(home: &Path, abs: &Path) -> bool {
    if abs.components().any(|component| {
        matches!(component, Component::Normal(part)
            if part == ".git" || part == ".oi" || part == ".oir")
    }) {
        return true;
    }
    if home.as_os_str().is_empty() {
        return false;
    }
    let config_home = home.join(".config");
    if has_path_prefix(abs, &config_home.join("oi"))
        || has_path_prefix(abs, &config_home.join("oir"))
    {
        return true;
    }
    if has_path_prefix(abs, &home.join(".config").join("fish")) {
        return true;
    }
    if abs.parent() == Some(home) {
        let base = abs.file_name().and_then(|name| name.to_str()).unwrap_or("");
        if matches!(
            base,
            ".bashrc"
                | ".bash_profile"
                | ".bash_login"
                | ".profile"
                | ".zshrc"
                | ".zshenv"
                | ".zprofile"
                | ".zlogin"
                | ".gitconfig"
                | ".npmrc"
                | ".pypirc"
                | ".netrc"
        ) {
            return true;
        }
    }
    false
}
