use super::gate_ctx::user_config_path_from;
use super::*;
use crate::kernel::mcp::{McpServerConfig, McpTransport};
use crate::kernel::types::PermissionMode;
use std::path::{Path, PathBuf};

mod gate_ctx;
mod hooks;
mod images;
mod mcp;
mod tool_use;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oir-dispatch-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn tool_ctx(cwd: &Path) -> ToolCtx {
    ToolCtx {
        cwd: cwd.to_path_buf(),
        data_dir: None,
        session: None,
        bash_timeout_ms: None,
    }
}

fn mcp_echo_config(dir: &Path, env: Vec<(String, String)>) -> McpServerConfig {
    std::fs::create_dir_all(dir).expect("mkdir");
    let script = dir.join("mcp_echo.py");
    std::fs::write(&script, crate::kernel::mcp::tests::FIXTURE_PY).expect("write fixture");
    McpServerConfig {
        name: "echo".to_owned(),
        transport: McpTransport::Stdio {
            command: "python3".to_owned(),
            args: vec![script.display().to_string()],
            env,
        },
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
