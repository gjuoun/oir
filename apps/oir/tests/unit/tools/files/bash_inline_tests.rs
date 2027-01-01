use super::*;
#[test]
fn foreground_timeout_ms_cases() {
    let ctx = ToolCtx::default();
    for command in [
        "cargo test -p oir -- context_effective_threshold 2>&1 | tail -50",
        "cargo build -p oir > /tmp/oir-build.log 2>&1",
        "cargo check -p oir --all-targets 2>&1 | tail -20",
        "cargo clippy -p oir",
        "CI_ENV=/x bash scripts/check.sh",
        "bun run scripts/feature-gate.ts . 113 build",
    ] {
        let __a = foreground_timeout_ms(command, &ctx);
        assert_eq!(__a, LONG_COMMAND_PROBE_MS, "{command}");
    }
    for command in ["echo ok", "grep -rn foo crates", "sleep 0.1; echo ok"] {
        let __a = foreground_timeout_ms(command, &ctx);
        assert_eq!(__a, DEFAULT_BASH_TIMEOUT_MS, "{command}");
    }
    // The test seam wins over the long-command probe.
    let seam = ToolCtx {
        bash_timeout_ms: Some(150),
        ..Default::default()
    };
    assert_eq!(foreground_timeout_ms("cargo test -p oir", &seam), 150);
}
