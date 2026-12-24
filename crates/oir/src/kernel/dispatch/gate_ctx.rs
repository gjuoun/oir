use super::*;

/// Load a GateCtx for cwd/mode plus config-file permission rules
/// (answers Q5: user config trusted, project config untrusted,
/// malformed permissions abort startup). config.rs does not parse
/// permissions, so this minimal reader lives here per the brief.
pub fn load_gate_ctx(cwd: &Path, mode: PermissionMode) -> Result<GateCtx, String> {
    let user = user_config_path();
    let project = cwd.join(".oir").join("config.json");
    load_gate_ctx_with(cwd, mode, user.as_deref(), &project)
}

/// Testable seam for load_gate_ctx with explicit config paths.
pub fn load_gate_ctx_with(
    cwd: &Path,
    mode: PermissionMode,
    user_path: Option<&Path>,
    project_path: &Path,
) -> Result<GateCtx, String> {
    let mut ctx = GateCtx::new(cwd, mode);
    if let Some(p) = user_path {
        if let Some(dir) = p.parent() {
            ctx = ctx.with_config_dir(dir);
        }
        apply_permissions(&mut ctx, p, true)?;
    }
    apply_permissions(&mut ctx, project_path, false)?;
    Ok(ctx)
}

fn user_config_path() -> Option<PathBuf> {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    user_config_path_from(&env)
}

/// Same config dir as config::load (OIR_CONFIG_DIR → XDG → HOME), so the
/// permission gate and config read the same config.json (OIR-30).
pub(super) fn user_config_path_from(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    config::config_dir_from(env).map(|dir| dir.join("config.json"))
}

fn apply_permissions(ctx: &mut GateCtx, path: &Path, trusted: bool) -> Result<(), String> {
    let Some(v) = read_json(path)? else {
        return Ok(());
    };
    let Some(perm) = v.get("permissions") else {
        return Ok(());
    };
    ctx.rules
        .add_config(perm, trusted, path.parent())
        .map_err(|e| format!("{}: invalid permissions: {e}", path.display()))
}

fn read_json(path: &Path) -> Result<Option<Value>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| format!("{}: invalid JSON: {e}", path.display()))
}
