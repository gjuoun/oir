use std::path::Path;

use super::profile::{Context, DEFAULT_CONTEXT};

/// Name of the built-in default sub-agent template.
pub const GENERAL_NAME: &str = "general";
/// Description advertised for the built-in `general` template.
pub const GENERAL_DESCRIPTION: &str = "General-purpose subagent for research and multi-step tasks (sees only the task unless context is fork)";
/// Body of the built-in `general` template: the pre-template worker role
/// (inherit the parent system prompt and tools, do only the assigned task).
pub const GENERAL_PROMPT: &str = "You are a general-purpose subagent working on a single self-contained task assigned by the main agent. Do only that task, use the tools available to you, and finish with a concise final report of what you found or did (paths, commands, and evidence included). You cannot spawn further subagent jobs.";

/// One sub-agent template: a markdown file (frontmatter + system-prompt
/// body) or the built-in `general` template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    /// Template name (file stem without `.md`, or `general`).
    pub name: String,
    /// One-line description listed in the agent_prompt preset list
    /// (required in files).
    pub description: String,
    /// Model override; `None` inherits the parent session's model.
    pub model: Option<String>,
    /// Effort override; `None` inherits the parent turn's effort.
    pub effort: Option<String>,
    /// Default context for jobs started with this template.
    pub context: Context,
    /// System-prompt body appended to the job's inherited base prompt.
    pub prompt: String,
}

impl Template {
    /// The built-in default template.
    #[must_use]
    pub fn general() -> Template {
        Template {
            name: GENERAL_NAME.to_owned(),
            description: GENERAL_DESCRIPTION.to_owned(),
            model: None,
            effort: None,
            context: DEFAULT_CONTEXT,
            prompt: GENERAL_PROMPT.to_owned(),
        }
    }
}

/// Registry holding only the built-in `general` template.
#[must_use]
pub fn default_templates() -> Vec<Template> {
    vec![Template::general()]
}

/// Normalized template name: trimmed, with the legacy `worker` name read
/// as the built-in `general` template.
#[must_use]
pub fn normalize_name(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed == "worker" {
        GENERAL_NAME.to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Look a template up by name (legacy `worker` resolves to `general`).
#[must_use]
pub fn lookup_template<'a>(templates: &'a [Template], name: &str) -> Option<&'a Template> {
    let wanted = normalize_name(name);
    templates.iter().find(|t| t.name == wanted)
}

/// Template names in registry order.
#[must_use]
pub fn template_names(templates: &[Template]) -> Vec<String> {
    templates.iter().map(|t| t.name.clone()).collect()
}

fn unquote(value: &str) -> &str {
    const DOUBLE_QUOTE: u8 = 34;
    const SINGLE_QUOTE: u8 = 39;
    let v = value.trim();
    let bytes = v.as_bytes();
    let quoted = bytes.len() >= 2
        && ((bytes[0] == DOUBLE_QUOTE && bytes[bytes.len() - 1] == DOUBLE_QUOTE)
            || (bytes[0] == SINGLE_QUOTE && bytes[bytes.len() - 1] == SINGLE_QUOTE));
    if quoted { &v[1..v.len() - 1] } else { v }
}

/// Parse one template file: YAML-ish frontmatter between `---` lines plus
/// the markdown body. `description` is required (it is listed in the
/// agent_prompt preset list); `model`, `effort` and `context`
/// (fresh|fork, default fresh) are optional. Unknown keys (including a
/// legacy `background`) are ignored: jobs always run in the background.
pub fn parse_template(name: &str, text: &str) -> Result<Template, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    let first = lines.next().unwrap_or("");
    if first.trim() != "---" {
        return Err(format!(
            "template {name:?} has no frontmatter (expected a leading --- block with a description)"
        ));
    }
    let mut description: Option<String> = None;
    let mut model: Option<String> = None;
    let mut effort: Option<String> = None;
    let mut context = DEFAULT_CONTEXT;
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
        let value = unquote(value).trim().to_owned();
        match key.trim().to_ascii_lowercase().as_str() {
            "description" => description = Some(value),
            "model" => model = (!value.is_empty()).then_some(value),
            "effort" => effort = (!value.is_empty()).then_some(value),
            "context" => {
                context = Context::parse(&value)
                    .ok_or_else(|| format!("invalid context {value:?} (expected fresh or fork)"))?;
            }
            _ => {}
        }
    }
    let Some(start) = body_start else {
        return Err(format!("template {name:?} frontmatter is not closed"));
    };
    let description = description
        .filter(|d| !d.trim().is_empty())
        .ok_or_else(|| format!("template {name:?} is missing the required description"))?;
    Ok(Template {
        name: normalize_name(name),
        description,
        model,
        effort,
        context,
        prompt: text[start..].trim().to_owned(),
    })
}

fn load_dir(templates: &mut Vec<Template>, dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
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
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(template) = parse_template(stem, &text) else {
            continue;
        };
        if let Some(existing) = templates.iter_mut().find(|t| t.name == template.name) {
            *existing = template;
        } else {
            templates.push(template);
        }
    }
}

/// Load the template registry: the built-in `general` template first
/// (unless `general_enabled` is false), then `*.md` files from the global
/// agents dir, then from the project agents dir (same-name templates in a
/// later dir replace earlier ones). Invalid files are skipped.
#[must_use]
pub fn load_templates(
    global_agents_dir: Option<&Path>,
    project_agents_dir: &Path,
    general_enabled: bool,
) -> Vec<Template> {
    let mut templates = Vec::new();
    if general_enabled {
        templates.push(Template::general());
    }
    if let Some(dir) = global_agents_dir {
        load_dir(&mut templates, dir);
    }
    load_dir(&mut templates, project_agents_dir);
    templates
}
