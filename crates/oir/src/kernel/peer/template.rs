//! Peer templates: strict markdown frontmatter + role-prompt body.
//! Unknown keys (including misspellings), malformed lines, duplicate
//! keys and unsupported `type` values are errors; loading collects
//! per-name errors instead of failing the whole config load, so a bad
//! peer template only affects the peer surface (listing shows it,
//! tools exclude it).

use std::collections::BTreeMap;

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
    /// Valid templates (project layer wins on same name).
    pub templates: Vec<PeerTemplate>,
    /// Errors of names whose winning layer failed to parse.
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

type LayerEntry = Result<PeerTemplate, PeerLoadError>;

fn read_dir_into(dir: &Path, entries: &mut BTreeMap<String, LayerEntry>, project: bool) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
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
        let entry = match std::fs::read_to_string(&path) {
            Ok(text) => parse_peer_template(stem, &text)
                .and_then(|t| check_layer(stem, t, project))
                .map_err(|message| PeerLoadError {
                    name: stem.to_owned(),
                    path: path.clone(),
                    message,
                }),
            Err(e) => Err(PeerLoadError {
                name: stem.to_owned(),
                path: path.clone(),
                message: format!("peer template {stem:?} cannot be read: {e}"),
            }),
        };
        entries.insert(stem.to_owned(), entry);
    }
}

/// Project layer (`<cwd>/.oir/peers`, untrusted) only allows `type:
/// oir` templates: they are prompt-only, like project subagent
/// templates. A `type: acp` template executes an arbitrary command
/// with the daemon's environment, so it is rejected outside the user
/// config layer (mirrors the `append_system_prompt` layer rule).
fn check_layer(name: &str, template: PeerTemplate, project: bool) -> Result<PeerTemplate, String> {
    if project && template.kind == PeerKind::Acp {
        return Err(format!(
            "peer template {name:?} has type acp: acp peers run external commands and are \
             only allowed in the user config layer (project layer allows type oir only)"
        ));
    }
    Ok(template)
}

/// Load peer templates: global peers dir first, then project
/// `<cwd>/.oir/peers`. A project-layer template replaces the global
/// one of the same name whatever either layer's parse outcome (a bad
/// project template shadows a good global one: fail-closed).
#[must_use]
pub fn load_peer_templates(global_peers_dir: Option<&Path>, project_peers_dir: &Path) -> PeerLoad {
    let mut entries: BTreeMap<String, LayerEntry> = BTreeMap::new();
    if let Some(dir) = global_peers_dir {
        read_dir_into(dir, &mut entries, false);
    }
    read_dir_into(project_peers_dir, &mut entries, true);
    let mut load = PeerLoad::default();
    for (_, entry) in entries {
        match entry {
            Ok(template) => load.templates.push(template),
            Err(error) => load.errors.push(error),
        }
    }
    load
}

/// Look a template up by exact name.
#[must_use]
pub fn lookup_peer<'a>(templates: &'a [PeerTemplate], name: &str) -> Option<&'a PeerTemplate> {
    templates.iter().find(|t| t.name == name)
}
