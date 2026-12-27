use super::*;
use std::path::{Path, PathBuf};

mod hooks;
mod images;
#[cfg(feature = "tls")]
mod mcp;
mod tool_use;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("oir-dispatch-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tool_ctx(cwd: &Path) -> ToolCtx {
    ToolCtx {
        cwd: cwd.to_path_buf(),
        data_dir: None,
        session: None,
        bash_timeout_ms: None,
    }
}

fn hook_script(dir: &Path, name: &str, body: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write hook script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("chmod hook script");
    }
    format!("/bin/sh {}", path.display())
}

fn hook(event: HookEvent, command: String) -> HookSpec {
    HookSpec {
        event,
        command,
        matcher: String::new(),
        timeout_ms: 10_000,
        trusted: true,
    }
}
