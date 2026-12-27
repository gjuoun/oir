//! Peer templates: strict markdown frontmatter + role-prompt body.
//! Unknown keys (including misspellings) and non-acp `type` values
//! are errors; loading collects per-file errors instead of failing
//! the whole config load, so a bad peer template only affects the
//! peer surface (listing shows it, tools exclude it).

use std::collections::{BTreeMap, HashSet};

use super::template_parse::{parse_command, parse_env, unquote};
use std::path::{Path, PathBuf};

/// The only peer kind M1 implements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerKind {
    /// ACP over stdio JSON-RPC.
    Acp,
}

impl PeerKind {
    /// Wire name used in templates and listings.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            PeerKind::Acp => "acp",
        }
    }
}

/// One parsed peer template file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerTemplate {
    /// Template name (file stem without `.md`).
    pub name: String,
    /// Adapter kind (M1: only acp parses).
    pub kind: PeerKind,
    /// Harness argv; first element is the program.
    pub command: Vec<String>,
    /// Model id applied on connect (agy: session/set_model;
    /// opencode: model config option). None = harness default.
    pub model: Option<String>,
    /// Effort applied when the harness exposes an effort config
    /// option (agy encodes effort in the model id instead).
    pub effort: Option<String>,
    /// Session mode applied when the harness exposes a mode config
    /// option.
    pub mode: Option<String>,
    /// One-line description shown by `oir peers` (required).
    pub description: String,
    /// Extra environment layered over the parent env for the child.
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
    let mut kind: Option<String> = None;
    let mut command: Option<Vec<String>> = None;
    let mut model: Option<String> = None;
    let mut effort: Option<String> = None;
    let mut mode: Option<String> = None;
    let mut description: Option<String> = None;
    let mut env: BTreeMap<String, String> = BTreeMap::new();
    let mut body_start: Option<usize> = None;
    let mut offset = first.len() + 1;
    for line in &mut lines {
        let line_start = offset;
        offset += line.len() + 1;
        if line.trim() == "---" {
            body_start = Some(offset);
            break;
        }
        let _ = line_start;
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let raw_value = value.trim();
        match key.as_str() {
            "type" => kind = Some(unquote(raw_value)),
            "command" => command = Some(parse_command(name, raw_value)?),
            "model" => model = nonempty(unquote(raw_value)),
            "effort" => effort = nonempty(unquote(raw_value)),
            "mode" => mode = nonempty(unquote(raw_value)),
            "description" => description = nonempty(unquote(raw_value)),
            "env" => env = parse_env(name, raw_value)?,
            other => {
                return Err(format!(
                    "peer template {name:?} has unknown frontmatter key {other:?} \
                     (allowed: {})",
                    ALLOWED_KEYS.join(", ")
                ));
            }
        }
    }
    let Some(start) = body_start else {
        return Err(format!("peer template {name:?} frontmatter is not closed"));
    };
    let kind = match kind.as_deref() {
        Some("acp") => PeerKind::Acp,
        Some(other) => {
            return Err(format!(
                "peer template {name:?} has unsupported type {other:?} (M1 supports only \"acp\")"
            ));
        }
        None => {
            return Err(format!(
                "peer template {name:?} is missing the required type (expected \"acp\")"
            ));
        }
    };
    let command =
        command.ok_or_else(|| format!("peer template {name:?} is missing the required command"))?;
    let description = description
        .ok_or_else(|| format!("peer template {name:?} is missing the required description"))?;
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
