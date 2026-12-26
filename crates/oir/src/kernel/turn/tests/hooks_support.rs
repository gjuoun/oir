use super::*;
use crate::kernel::hooks::HookSpec;

pub(super) fn hook_script(dir: &Path, name: &str, body: &str) -> String {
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

pub(super) fn hook(event: HookEvent, command: String) -> HookSpec {
    HookSpec {
        event,
        command,
        matcher: String::new(),
        timeout_ms: 10_000,
        trusted: true,
    }
}
