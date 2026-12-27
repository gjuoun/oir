//! Peer templates: strict markdown frontmatter + role-prompt body.
//! Unknown keys (including misspellings) and unsupported `type` values
//! are errors; loading collects per-file errors instead of failing
//! the whole config load, so a bad peer template only affects the
//! peer surface (listing shows it, tools exclude it).

use std::collections::{BTreeMap, HashSet};

use super::template_parse::{parse_command, parse_env, unquote};
use std::path::{Path, PathBuf};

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
    /// Valid templates (invalid names excluded; project wins).
    pub templates: Vec<PeerTemplate>,
    /// Per-file parse errors, in load order.
    pub errors: Vec<PeerLoadError>,
}

const ALLOWED_KEYS: [&str; 7] = [
    "type",
    "command",
    "model",
    "effort",
    "mode",
    "description",
    "env",
];

/// Frontmatter keys allowed for `type: oir` (no command/mode/env).
const OIR_KEYS: [&str; 4] = ["type", "description", "model", "effort"];

/// Parse one peer template file: strict frontmatter between `---`
/// lines plus the markdown body as the role prompt.
pub fn parse_peer_template(name: &str, text: &str) -> Result<PeerTemplate, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    let first = lines.next().unwrap_or("");
    if first.trim() != "---" {
        return Err(format!(
            "peer template {name:?} has no frontmatter (expected a leading --- block)"
        ));
    }
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    let mut body_start: Option<usize> = None;
    let mut offset = first.len() + 1;
    for line in &mut lines {
        offset += line.len() + 1;
        if line.trim() == "---" {
            body_start = Some(offset);
            break;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        if !ALLOWED_KEYS.contains(&key.as_str()) {
            return Err(format!(
                "peer template {name:?} has unknown frontmatter key {key:?} \
                 (allowed: {})",
                ALLOWED_KEYS.join(", ")
            ));
        }
        fields.insert(key, value.trim().to_owned());
    }
    let Some(start) = body_start else {
        return Err(format!("peer template {name:?} frontmatter is not closed"));
    };
    let kind = match fields.get("type").map(|v| unquote(v)) {
        Some(k) if k == "acp" => PeerKind::Acp,
        Some(k) if k == "oir" => PeerKind::Oir,
        Some(other) => {
            return Err(format!(
                "peer template {name:?} has unsupported type {other:?} \
                 (supported: \"acp\", \"oir\")"
            ));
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
    let description = fields
        .get("description")
        .and_then(|v| nonempty(unquote(v)))
        .ok_or_else(|| format!("peer template {name:?} is missing the required description"))?;
    let model = fields.get("model").and_then(|v| nonempty(unquote(v)));
    let effort = fields.get("effort").and_then(|v| nonempty(unquote(v)));
    let (command, mode, env) = if kind == PeerKind::Acp {
        let command = fields
            .get("command")
            .ok_or_else(|| format!("peer template {name:?} is missing the required command"))?;
        let mode = fields.get("mode").and_then(|v| nonempty(unquote(v)));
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
        env,
        prompt: text[start..].trim().to_owned(),
    })
}

fn nonempty(value: String) -> Option<String> {
    (!value.trim().is_empty()).then_some(value)
}

fn load_dir(load: &mut PeerLoad, dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path
            .extension()
            .is_none_or(|e| !e.eq_ignore_ascii_case("md"))
        {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => match parse_peer_template(stem, &text) {
                Ok(template) => {
                    if let Some(existing) =
                        load.templates.iter_mut().find(|t| t.name == template.name)
                    {
                        *existing = template;
                    } else {
                        load.templates.push(template);
                    }
                }
                Err(message) => load.errors.push(PeerLoadError {
                    name: stem.to_owned(),
                    path: path.clone(),
                    message,
                }),
            },
            Err(e) => load.errors.push(PeerLoadError {
                name: stem.to_owned(),
                path: path.clone(),
                message: format!("peer template {stem:?} cannot be read: {e}"),
            }),
        }
    }
}

/// Load peer templates: global peers dir first, then project
/// `<cwd>/.oir/peers` (same-name project templates replace global
/// ones). Parse failures are collected in `errors` and the affected
/// names are excluded from `templates`.
#[must_use]
pub fn load_peer_templates(global_peers_dir: Option<&Path>, project_peers_dir: &Path) -> PeerLoad {
    let mut load = PeerLoad::default();
    if let Some(dir) = global_peers_dir {
        load_dir(&mut load, dir);
    }
    load_dir(&mut load, project_peers_dir);
    let bad: HashSet<String> = load.errors.iter().map(|e| e.name.clone()).collect();
    load.templates.retain(|t| !bad.contains(&t.name));
    load
}

/// Look a template up by exact name.
#[must_use]
pub fn lookup_peer<'a>(templates: &'a [PeerTemplate], name: &str) -> Option<&'a PeerTemplate> {
    templates.iter().find(|t| t.name == name)
}
