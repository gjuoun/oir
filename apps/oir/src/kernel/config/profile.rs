//! Profile selection and config-root resolution (OIR-191).
//!
//! A profile name is a preset name without the `oir-` prefix
//! (`oir-headless` -> `headless`, `oir-relay` -> `relay`); the default
//! profile is `default`. The config root for a profile is
//! `$HOME/.oir/profile/<profile>` (fixed layer, so `relay` never
//! collides with the relay workflow state dir `~/.oir/relay`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The profile used when neither CLI nor env selects one.
pub const DEFAULT_PROFILE: &str = "default";

/// Normalizes a raw profile/preset name: trims, strips one leading
/// `oir-` preset prefix, and validates it is a single safe path
/// component (letters, digits, `-`, `_`, `.` but not `.`/`..`).
pub fn normalize_profile(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let name = trimmed.strip_prefix("oir-").unwrap_or(trimmed);
    let valid = !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !valid {
        return Err(format!(
            "invalid profile {raw:?}: expected a profile name such as default, headless, or relay (a preset name with the oir- prefix stripped)"
        ));
    }
    Ok(name.to_owned())
}

/// Resolves the active profile: explicit CLI value wins, then
/// `$OIR_PROFILE`, then `default`.
pub fn profile_from_env(
    env: &BTreeMap<String, String>,
    explicit: Option<&str>,
) -> Result<String, String> {
    if let Some(raw) = explicit {
        return normalize_profile(raw);
    }
    match env.get("OIR_PROFILE") {
        Some(raw) if !raw.trim().is_empty() => normalize_profile(raw),
        _ => Ok(DEFAULT_PROFILE.to_owned()),
    }
}

pub(super) fn home_of(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    env.get("HOME")
        .map(String::as_str)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The legacy config dir (`$XDG_CONFIG_HOME/oir`, else `$HOME/.config/oir`).
pub(super) fn legacy_config_dir(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    if let Some(xdg) = env
        .get("XDG_CONFIG_HOME")
        .map(String::as_str)
        .filter(|v| !v.is_empty())
    {
        return Some(PathBuf::from(xdg).join("oir"));
    }
    home_of(env).map(|home| home.join(".config").join("oir"))
}

/// True when the first real config load would migrate a legacy config
/// dir into the resolved one (so startup preload must stay lazy).
pub fn legacy_migration_pending(env: &BTreeMap<String, String>) -> bool {
    if env.get("OIR_CONFIG_DIR").is_some_and(|v| !v.is_empty()) {
        return false;
    }
    let Ok(profile) = profile_from_env(env, None) else {
        return true;
    };
    if profile != DEFAULT_PROFILE {
        return false;
    }
    let (Some(target), Some(legacy)) = (
        super::load::resolve_config_dir(env, &profile),
        legacy_config_dir(env),
    ) else {
        return false;
    };
    legacy != target
        && legacy.is_dir()
        && !target.join("config.json").exists()
        && !target.join("oir.db").exists()
}

pub(super) fn profile_root(home: &std::path::Path, profile: &str) -> PathBuf {
    home.join(".oir").join("profile").join(profile)
}

/// Migrates a legacy dir into the default profile root (load path only).
pub(super) fn migrate_legacy_if_needed(
    env: &BTreeMap<String, String>,
    profile: &str,
    target: &Path,
) -> PathBuf {
    if profile != DEFAULT_PROFILE {
        return target.to_path_buf();
    }
    let Some(legacy) = legacy_config_dir(env) else {
        return target.to_path_buf();
    };
    if legacy == target
        || !legacy.is_dir()
        || target.join("config.json").exists()
        || target.join("oir.db").exists()
    {
        return target.to_path_buf();
    }
    match move_legacy_contents(&legacy, target) {
        Ok(()) => target.to_path_buf(),
        Err(_) => legacy,
    }
}

fn move_legacy_contents(legacy: &Path, target: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(target)?;
    for entry in std::fs::read_dir(legacy)? {
        let entry = entry?;
        let dest = target.join(entry.file_name());
        if !dest.exists() {
            match std::fs::rename(entry.path(), &dest) {
                Ok(()) => {}
                // Vanished source: a racing loader already moved it.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && !entry.path().exists() => {}
                Err(e) => return Err(e),
            }
        }
    }
    let _ = std::fs::remove_dir(legacy);
    Ok(())
}
