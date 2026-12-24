use std::path::Path;

use super::parse::wildcard;
use super::types::Rule;

const WRAPPERS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "ksh",
    "pwsh",
    "powershell",
    "cmd",
    "python",
    "python3",
    "python2",
    "node",
    "deno",
    "bun",
    "ruby",
    "perl",
    "php",
    "lua",
    "tclsh",
    "osascript",
    "env",
    "sudo",
    "doas",
    "su",
    "xargs",
    "find",
    "eval",
    "exec",
    "command",
    "builtin",
    "nohup",
    "time",
    "timeout",
    "nice",
    "ionice",
    "watch",
    "ssh",
    "script",
    "busybox",
    "npx",
    "pnpx",
    "bunx",
    "uvx",
    "pipx",
    "awk",
    "gawk",
    "sed",
    "make",
    "parallel",
    "strace",
    "gdb",
    "chroot",
    "unshare",
    "flock",
    "stdbuf",
    "setsid",
    "systemd-run",
    "docker",
    "podman",
    "kubectl",
    "git",
];

const SCRIPT_RUNNERS: &[&str] = &[
    "npm run",
    "npm exec",
    "pnpm run",
    "pnpm exec",
    "pnpm dlx",
    "yarn run",
    "yarn dlx",
    "bun run",
    "cargo run",
    "go run",
    "uv run",
    "poetry run",
    "pdm run",
    "mise run",
    "mise exec",
    "just",
    "task",
];

fn is_shell_tool(tool: &str) -> bool {
    tool == "bash" || tool == "*" || wildcard(tool, "bash")
}

/// allow 规则是否宽到足以运行任意程序：裸工具、以 * 开头、解释器/包装器/
/// 脚本运行器加通配。
pub fn broad_shell(rule: &Rule) -> bool {
    if !is_shell_tool(&rule.tool) {
        return false;
    }
    let Some(raw_spec) = rule.spec.as_deref() else {
        return true;
    };
    let mut spec = raw_spec.trim();
    if spec.is_empty() || spec.starts_with('*') {
        return true;
    }
    if let Some(stripped) = spec.strip_suffix(":*") {
        spec = stripped;
    } else if let Some(stripped) = spec.strip_suffix(" *") {
        spec = stripped;
    } else if !spec.contains('*') {
        return false;
    }
    let prefix = spec.split('*').next().unwrap_or("").trim();
    if prefix.is_empty() || runs_anything(prefix) {
        return true;
    }
    for &runner in SCRIPT_RUNNERS {
        if prefix.starts_with(runner)
            && (prefix.len() == runner.len() || prefix.as_bytes().get(runner.len()) == Some(&b' '))
        {
            return true;
        }
    }
    false
}

pub(super) fn runs_anything(prefix: &str) -> bool {
    let mut tokens = prefix.split([' ', '\t']).filter(|s| !s.is_empty());
    let Some(first) = tokens.next() else {
        return true;
    };
    let prog = Path::new(first)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(first);
    let sub = tokens.next();
    for &wrapper in WRAPPERS {
        if prog == wrapper {
            let scoped = matches!(prog, "git" | "docker" | "podman" | "kubectl" | "make");
            if scoped && sub.is_some_and(|s| s != "exec" && s != "run" && s != "-c") {
                return false;
            }
            return true;
        }
    }
    false
}

/// `git status --short` -> `git status`；`ls -la` -> `ls`；`./x.sh a` -> `./x.sh a`。
/// 跳过前置 `VAR=value` 赋值。
pub fn command_prefix(cmd: &str) -> &str {
    let bytes = cmd.as_bytes();
    let mut i = 0usize;
    let mut first_start = None;
    let mut first_end = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        while i < bytes.len() && !(bytes[i] == b' ' || bytes[i] == b'\t') {
            i += 1;
        }
        let end = i;
        let token = &cmd[start..end];
        if first_start.is_none()
            && token.contains('=')
            && !token.starts_with('=')
            && !token.starts_with('-')
        {
            continue;
        }
        first_start = Some(start);
        first_end = end;
        break;
    }
    let Some(start) = first_start else {
        return "";
    };
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    if i >= bytes.len() {
        return &cmd[start..first_end];
    }
    let second_start = i;
    while i < bytes.len() && !(bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    let second_end = i;
    let second = &cmd[second_start..second_end];
    let word = !second.is_empty()
        && !second.starts_with('-')
        && second
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b':');
    if !word {
        return &cmd[start..first_end];
    }
    &cmd[start..second_end]
}
