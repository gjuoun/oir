//! Peer templates: strict markdown frontmatter + role-prompt body.
//! Unknown keys (including misspellings), malformed lines, duplicate
//! keys and unsupported `type` values are errors; loading collects
//! per-name errors instead of failing the whole config load, so a bad
//! peer template only affects the peer surface (listing shows it,
//! tools exclude it).

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::template_parse::{parse_command, parse_env, unquote};

/// Peer kinds: an external harness over ACP, or another oir session in
/// the same daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerKind {
    /// ACP over stdio JSON-RPC.
    Acp,
    /// Another oir session in the same daemon.
    Oir,
}

impl PeerKind {
    /// Wire name used in templates and listings.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            PeerKind::Acp => "acp",
            PeerKind::Oir => "oir",
        }
    }
}

/// One parsed peer template file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerTemplate {
    /// Template name (file stem without `.md`).
    pub name: String,
    /// Adapter kind (`acp` or `oir`).
    pub kind: PeerKind,
    /// Harness argv; first element is the program (empty for `oir`).
    pub command: Vec<String>,
    /// Model id applied on connect (agy: session/set_model;
    /// opencode: model config option), or the peer session's model
    /// override for `oir`. None = default model.
    pub model: Option<String>,
    /// Effort applied when the harness exposes an effort config
    /// option (agy encodes effort in the model id instead), or the
    /// peer session's effort override for `oir`.
    pub effort: Option<String>,
    /// Session mode applied when the harness exposes a mode config
    /// option (never set for `oir`).
    pub mode: Option<String>,
    /// One-line description shown by `oir peers` (required).
    pub description: String,
    /// Extra environment layered over the parent env for the child
    /// (never set for `oir`).
    pub env: BTreeMap<String, String>,
    /// Working directory for new jobs from this template; None =
    /// inherit the parent session's cwd.
    pub workdir: Option<String>,
    /// Role prompt body; sent with the first task of a session.
    pub prompt: String,
}

/// One template file that failed to parse, kept for listing/tool
/// errors instead of failing config load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerLoadError {
    /// Template name (file stem).
    pub name: String,
    /// Offending file path.
    pub path: PathBuf,
    /// Parser error naming the file/key.
    pub message: String,
}

/// Result of loading both peer template layers.
#[derive(Debug, Default)]
pub struct PeerLoad {
    /// Valid templates (project layer wins on same name).
    pub templates: Vec<PeerTemplate>,
    /// Errors of names whose winning layer failed to parse.
    pub errors: Vec<PeerLoadError>,
}

const ALLOWED_KEYS: [&str; 8] = [
    "type",
    "command",
    "model",
    "effort",
    "mode",
    "description",
    "env",
    "workdir",
];

/// Frontmatter keys allowed for `type: oir` (no command/mode/env).
const OIR_KEYS: [&str; 5] = ["type", "description", "model", "effort", "workdir"];

/// Parse one peer template file: strict frontmatter between `---`
/// lines plus the markdown body as the role prompt. Line offsets are
/// byte-exact (split_inclusive), so CRLF files and a closing `---`
/// without a trailing newline parse correctly.
pub fn parse_peer_template(name: &str, text: &str) -> Result<PeerTemplate, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    let first = lines.next().unwrap_or("");
    if first.trim() != "---" {
        return Err(format!(
            "peer template {name:?} has no frontmatter (expected a leading --- block)"
        ));
    }
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    let mut body_start: Option<usize> = None;
    let mut offset = first.len();
    for raw in lines {
        offset += raw.len();
        let line = raw.trim_end_matches('\n').trim_end_matches('\r');
        if line.trim() == "---" {
            body_start = Some(offset);
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            return Err(format!(
                "peer template {name:?} has an invalid frontmatter line {trimmed:?} \
                 (expected key: value)"
            ));
        };
        let key = key.trim().to_ascii_lowercase();
        if !ALLOWED_KEYS.contains(&key.as_str()) {
            return Err(format!(
                "peer template {name:?} has unknown frontmatter key {key:?} \
                 (allowed: {})",
                ALLOWED_KEYS.join(", ")
            ));
        }
        if fields.contains_key(&key) {
            return Err(format!(
                "peer template {name:?} repeats frontmatter key {key:?}"
            ));
        }
        fields.insert(key, value.trim().to_owned());
    }
    let Some(start) = body_start else {
        return Err(format!("peer template {name:?} frontmatter is not closed"));
    };
    let kind = match fields.get("type") {
        Some(v) => {
            let k = unquote(v).map_err(|e| format!("peer template {name:?}: type {e}"))?;
            match k.as_str() {
                "acp" => PeerKind::Acp,
                "oir" => PeerKind::Oir,
                other => {
                    return Err(format!(
                        "peer template {name:?} has unsupported type {other:?} \
                         (supported: \"acp\", \"oir\")"
                    ));
                }
            }
        }
        None => {
            return Err(format!(
                "peer template {name:?} is missing the required type \
                 (expected \"acp\" or \"oir\")"
            ));
        }
    };
    if kind == PeerKind::Oir {
        for key in ["command", "mode", "env"] {
            if fields.contains_key(key) {
                return Err(format!(
                    "peer template {name:?} key {key:?} is not allowed for type oir \
                     (allowed: {})",
                    OIR_KEYS.join(", ")
                ));
            }
        }
    }
    let description = opt_field(name, "description", &fields)?
        .ok_or_else(|| format!("peer template {name:?} is missing the required description"))?;
    let workdir = opt_field(name, "workdir", &fields)?;
    let model = opt_field(name, "model", &fields)?;
    let effort = opt_field(name, "effort", &fields)?;
    let (command, mode, env) = if kind == PeerKind::Acp {
        let command = fields
            .get("command")
            .ok_or_else(|| format!("peer template {name:?} is missing the required command"))?;
        let mode = opt_field(name, "mode", &fields)?;
        let env = fields
            .get("env")
            .map(|v| parse_env(name, v))
            .transpose()?
            .unwrap_or_default();
        (parse_command(name, command)?, mode, env)
    } else {
        (Vec::new(), None, BTreeMap::new())
    };
    Ok(PeerTemplate {
        name: name.to_owned(),
        kind,
        command,
        model,
        effort,
        mode,
        description,
        workdir,
        env,
        prompt: text[start..].trim().to_owned(),
    })
}

fn opt_field(
    name: &str,
    key: &str,
    fields: &BTreeMap<String, String>,
) -> Result<Option<String>, String> {
    let Some(raw) = fields.get(key) else {
        return Ok(None);
    };
    let value = unquote(raw).map_err(|e| format!("peer template {name:?}: {key} {e}"))?;
    Ok((!value.trim().is_empty()).then_some(value))
}
