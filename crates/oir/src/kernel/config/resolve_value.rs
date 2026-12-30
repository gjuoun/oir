use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use super::types::ConfigError;
use super::values::string_value;

/// Timeout for `!command` config values (pi resolve-config-value parity).
pub(super) const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);

/// Resolves one config string value against an env map (OIR-191, pi
/// `resolve-config-value` parity): a leading `!` runs a shell command
/// (stdout trimmed, 10s timeout), `${NAME}` interpolates env vars
/// (embedded allowed), anything else is a literal.
pub(super) fn resolve_config_string(
    path: &Path,
    key: &str,
    raw: &str,
    env: &BTreeMap<String, String>,
) -> Result<String, ConfigError> {
    resolve_config_value(raw, env).map_err(|message| ConfigError::InvalidValue {
        path: path.to_path_buf(),
        key: key.to_string(),
        message,
    })
}

/// `resolve_config_string` plus the type check (string JSON value in,
/// resolved string out).
pub(super) fn resolved_string_value(
    path: &Path,
    key: &str,
    value: &Value,
    env: &BTreeMap<String, String>,
) -> Result<String, ConfigError> {
    let raw = string_value(path, key, value)?;
    resolve_config_string(path, key, &raw, env)
}

/// Env-map form of config value resolution (for callers like the MCP
/// parser that report plain string errors). See
/// `resolve_config_string` for the three forms.
pub(crate) fn resolve_config_value(
    raw: &str,
    env: &BTreeMap<String, String>,
) -> Result<String, String> {
    resolve_with_timeout(raw, env, COMMAND_TIMEOUT)
}

pub(super) fn resolve_with_timeout(
    raw: &str,
    env: &BTreeMap<String, String>,
    timeout: Duration,
) -> Result<String, String> {
    if let Some(command) = raw.strip_prefix('!') {
        let command = command.trim();
        if command.is_empty() {
            return Err("`!` config value has an empty command".to_string());
        }
        return run_config_command(command, env, timeout);
    }
    interpolate_env(raw, env)
}

fn interpolate_env(raw: &str, env: &BTreeMap<String, String>) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            return Err(format!("unclosed `${{` in config value {raw:?}"));
        };
        let name = &after[..end];
        let valid = {
            let mut chars = name.chars();
            matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        };
        if !valid {
            return Err(format!(
                "invalid variable name {name:?} in config value {raw:?}"
            ));
        }
        match env.get(name) {
            Some(value) => out.push_str(value),
            None => {
                return Err(format!(
                    "environment variable {name} is not set (referenced by config value {raw:?})"
                ));
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn run_config_command(
    command: &str,
    env: &BTreeMap<String, String>,
    timeout: Duration,
) -> Result<String, String> {
    use std::io::Read as _;
    use std::process::{Command, Stdio};
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", command]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    };
    cmd.envs(env.iter())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("config command {command:?} failed to start: {e}"))?;
    let mut stdout_pipe = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut pipe) = stdout_pipe.take() {
            let _ = pipe.read_to_string(&mut buf);
        }
        buf
    });
    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = reader.join();
                    return Err(format!(
                        "config command {command:?} timed out after {}s",
                        timeout.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => return Err(format!("config command {command:?} failed: {e}")),
        }
    };
    let stdout = reader.join().unwrap_or_default();
    if !status.success() {
        return Err(format!("config command {command:?} exited with {status}"));
    }
    Ok(stdout.trim().to_owned())
}
