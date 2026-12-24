use super::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::kernel::rules::{Effect, Rules};
use crate::kernel::types::PermissionMode;
static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "oir-hooks-test-{}-{}-{}",
            std::process::id(),
            n,
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }

    fn script(&self, name: &str, body: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .expect("chmod script");
        }
        format!("/bin/sh {}", path.display())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn spec(event: HookEvent, command: String) -> HookSpec {
    HookSpec {
        event,
        command,
        matcher: String::new(),
        timeout_ms: 10_000,
        trusted: true,
    }
}

fn ctx<'a>(
    dir: &'a Path,
    cancel: &'a CancellationToken,
    mode: PermissionMode,
    rules: &'a Rules,
) -> HookCtx<'a> {
    HookCtx {
        cwd: dir,
        session_id: "sid-test",
        cancel,
        mode,
        rules,
    }
}

mod matcher;
mod run;
