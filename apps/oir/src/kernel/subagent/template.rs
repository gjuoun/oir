use std::path::Path;

use super::profile::{Context, DEFAULT_CONTEXT};
use crate::NamedEnum;

/// One sub-agent template: a markdown file (frontmatter + system-prompt
/// body) in a user agents directory. There is no built-in template:
/// with no template files the registry is empty and the `agent_*`
/// tools are not declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    /// Template name (file stem without `.md`).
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
    /// Optional inner-tool allowlist (builtin + `mcp__*` wire names); `None` allows all.
    pub tools: Option<Vec<String>>,
    /// System-prompt body appended to the job's inherited base prompt.
    pub prompt: String,
}

/// The empty registry: no built-in templates. Callers without a
/// loaded registry start (and stay) with no sub-agent templates.
#[must_use]
pub fn default_templates() -> Vec<Template> {
    Vec::new()
}

/// Look a template up by exact name.
#[must_use]
pub fn lookup_template<'a>(templates: &'a [Template], name: &str) -> Option<&'a Template> {
    templates.iter().find(|t| t.name == name)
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

fn parse_tools(value: &str) -> Vec<String> {
    let __c1 = value.trim().strip_prefix('[');
    let __c2 = __c1.and_then(|s| s.strip_suffix(']'));
    let inner = __c2.unwrap_or(value.trim());
    inner
        .split(',')
        .map(|item| unquote(item).trim().to_owned())
        .filter(|item| !item.is_empty())
        .collect()
}

/// Parse one template file: YAML-ish frontmatter between `---` lines plus
/// the markdown body. `description` is required (it is listed in the
/// agent_prompt preset list); `model`, `effort`, `context`
/// (fresh|fork, default fresh) and `tools` (flow list `[a, b]` or
/// comma-separated names) are optional. Unknown keys (including a
/// legacy `background`) are ignored: jobs always run in the background.
/// The template name is the file stem passed in, used verbatim.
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
    let mut tools: Option<Vec<String>> = None;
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
        let raw_value = value.trim();
        let value = unquote(raw_value).trim().to_owned();
        match key.trim().to_ascii_lowercase().as_str() {
            "description" => description = Some(value),
            "model" => model = (!value.is_empty()).then_some(value),
            "effort" => effort = (!value.is_empty()).then_some(value),
            "context" => {
                context = Context::parse(&value)
                    .ok_or_else(|| format!("invalid context {value:?} (expected fresh or fork)"))?;
            }
            "tools" => tools = Some(parse_tools(raw_value)),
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
        name: name.to_owned(),
        description,
        model,
        effort,
        context,
        tools,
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

/// Load the template registry from `*.md` files in the global agents
/// dir, then from the project agents dir (same-name templates in a
/// later dir replace earlier ones). Invalid files are skipped; with
/// no valid files the registry is empty.
#[must_use]
pub fn load_templates(
    global_agents_dir: Option<&Path>,
    project_agents_dir: &Path,
) -> Vec<Template> {
    let mut templates = Vec::new();
    if let Some(dir) = global_agents_dir {
        load_dir(&mut templates, dir);
    }
    load_dir(&mut templates, project_agents_dir);
    templates
}
