//! Credential lookup (keychain) (owner: OIR-14 / M1-T3).
//!
//! macOS keychain first (security find-generic-password -s oi -a NAME -w),
//! then the oi-style 0600 secrets.json fallback: $OIR_CONFIG_DIR/secrets.json
//! when set, else $XDG_DATA_HOME/oir/secrets.json (or ~/.local/share/oir/secrets.json).
//! The secret value is never written, logged, debug-formatted, or included
//! in errors.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretError {
    /// The security command could not be spawned.
    SpawnFailed,
    /// Keychain output was not valid UTF-8.
    InvalidUtf8,
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretError::SpawnFailed => f.write_str("failed to spawn security command"),
            SecretError::InvalidUtf8 => f.write_str("keychain output is not valid UTF-8"),
        }
    }
}

impl std::error::Error for SecretError {}

/// Parse stdout of the security command: trim trailing CRLF, empty means
/// absent. Non-UTF-8 output is an error (never echoed back).
pub fn parse_keychain_output(stdout: &[u8]) -> Result<Option<String>, SecretError> {
    let text = std::str::from_utf8(stdout).map_err(|_| SecretError::InvalidUtf8)?;
    let trimmed = text.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed.to_owned()))
    }
}

/// Path of the 0600 fallback file: $OIR_CONFIG_DIR/secrets.json when set
/// (one profile = one dir, answers Q1), else $XDG_DATA_HOME/oir/secrets.json,
/// else $HOME/.local/share/oir/secrets.json.
pub fn secrets_file_path() -> Option<PathBuf> {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    secrets_file_path_from(&env)
}

/// Testable seam for secrets_file_path with an explicit env map.
pub fn secrets_file_path_from(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    let non_empty = |key: &str| env.get(key).map(String::as_str).filter(|v| !v.is_empty());
    if let Some(dir) = non_empty("OIR_CONFIG_DIR") {
        return Some(PathBuf::from(dir).join("secrets.json"));
    }
    if let Some(xdg) = non_empty("XDG_DATA_HOME") {
        return Some(PathBuf::from(xdg).join("oir").join("secrets.json"));
    }
    if let Some(home) = non_empty("HOME") {
        return Some(
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("oir")
                .join("secrets.json"),
        );
    }
    None
}

/// Read one entry from a secrets.json file at path. Missing or malformed
/// file (or missing/empty entry) yields Ok(None); never errors with content.
pub fn get_from_file(path: &std::path::Path, name: &str) -> Result<Option<String>, SecretError> {
    let Ok(bytes) = std::fs::read(path) else {
        return Ok(None);
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Ok(None);
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return Ok(None);
    };
    Ok(value
        .get(name)
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned))
}

/// Look up a credential by account name (service oi).
///
/// macOS: runs the security command with stdin/stderr null; non-zero exit
/// or empty output means absent, then the 0600 fallback file is consulted.
/// Err only when the command cannot be spawned or its output is not UTF-8
/// (on non-macOS platforms, only the fallback file applies).
pub fn get(name: &str) -> Result<Option<String>, SecretError> {
    #[cfg(target_os = "macos")]
    {
        let output = Command::new("security")
            .args(["find-generic-password", "-s", "oi", "-a", name, "-w"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(|_| SecretError::SpawnFailed)?;
        if output.status.success()
            && let Some(secret) = parse_keychain_output(&output.stdout)?
        {
            return Ok(Some(secret));
        }
        // Non-zero exit / empty output: fall through to the 0600 file.
    }
    if let Some(path) = secrets_file_path()
        && let Some(secret) = get_from_file(&path, name)?
    {
        return Ok(Some(secret));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::{SecretError, get, get_from_file, parse_keychain_output, secrets_file_path_from};
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    #[test]
    fn secrets_parse_keychain_output() {
        assert_eq!(
            parse_keychain_output(b"abc123\n").expect("utf8"),
            Some("abc123".to_owned())
        );
        assert_eq!(
            parse_keychain_output(b"abc123\r\n").expect("utf8"),
            Some("abc123".to_owned())
        );
        assert_eq!(parse_keychain_output(b"\n").expect("utf8"), None);
        assert_eq!(parse_keychain_output(b"").expect("utf8"), None);
        assert_eq!(
            parse_keychain_output(&[0xff, 0xfe]),
            Err(SecretError::InvalidUtf8)
        );
    }

    #[test]
    fn secrets_path_follows_config_dir() {
        let env = BTreeMap::from([
            ("OIR_CONFIG_DIR".to_string(), "/tmp/profile".to_string()),
            ("XDG_DATA_HOME".to_string(), "/tmp/data".to_string()),
            ("HOME".to_string(), "/tmp/home".to_string()),
        ]);
        assert_eq!(
            secrets_file_path_from(&env),
            Some(PathBuf::from("/tmp/profile/secrets.json"))
        );
        let mut env = env.clone();
        env.remove("OIR_CONFIG_DIR");
        assert_eq!(
            secrets_file_path_from(&env),
            Some(PathBuf::from("/tmp/data/oir/secrets.json"))
        );
        let env = BTreeMap::from([("HOME".to_string(), "/tmp/home".to_string())]);
        assert_eq!(
            secrets_file_path_from(&env),
            Some(PathBuf::from("/tmp/home/.local/share/oir/secrets.json"))
        );
    }

    #[test]
    fn secrets_fallback_file_reads_entry() {
        let dir = std::env::temp_dir().join("oir-secrets-test");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("secrets.json");
        std::fs::write(&path, "{\"magpie\": \"file-secret-value\"}").expect("write fixture");
        assert_eq!(
            get_from_file(&path, "magpie").expect("read"),
            Some("file-secret-value".to_owned())
        );
        assert_eq!(get_from_file(&path, "anthropic").expect("read"), None);
        assert_eq!(
            get_from_file(&dir.join("missing.json"), "magpie").expect("read"),
            None
        );
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn secrets_get_missing_returns_none() {
        // A missing keychain item (and no fallback entry) is Ok(None),
        // never an error and never panics. Use a name that cannot exist
        // in the fallback file either.
        let got = get("oir-test-nonexistent-item-9f3b7a").expect("missing is Ok(None)");
        assert_eq!(got, None);
    }
}
