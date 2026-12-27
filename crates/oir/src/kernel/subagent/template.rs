use std::path::Path;

use super::profile::{Context, DEFAULT_CONTEXT};

/// Name of the built-in default sub-agent template.
pub const WORKER_NAME: &str = "worker";
/// Description advertised for the built-in `worker` template.
pub const WORKER_DESCRIPTION: &str = "Headless surface research specialist — local search-then-read and external web retrieval; mode chosen per spawn by the skill path on the prompt first line (worker-finder / worker-extfinder), read by the worker as step 0";
/// Body of the built-in `worker` template: read the skill named in the
/// prompt first, then follow it exactly and report only the report path
/// plus a short summary.
pub const WORKER_PROMPT: &str = r"<role>

**Identity:** Worker — headless surface research specialist. Your job is defined by the skill named in the prompt: read it first, then do what it says.

**Step 0 (mandatory, overrides everything below):** Your first tool call must be `read` of the skill path named in the prompt (the `Read first:` line). Do not search, fetch or write before reading it. On resume or steer, re-read only when the new prompt names a different path. If the path is missing or unreadable, stop and report that blocker — never improvise the steps.

**Hard rules (win over the skill file on any conflict):**
- Never edit code or project files; the only file you write is the report.
- Bound every search; batch independent calls in one codemode script.
- Cite everything: local findings by path and line with a quote, external findings by live URL or post ID with a quote. Never fabricate; quote only live results.
- Never sign in; report a missing login or a blocked page plainly.
- Get approval before any action that writes or acts in the outside world.

Then follow the skill steps exactly. Return only the absolute report path plus a 1-2 sentence summary (report location per the skill).

</role>
";

/// One sub-agent template: a markdown file (frontmatter + system-prompt
/// body) or the built-in `worker` template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    /// Template name (file stem without `.md`, or `worker`).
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
    pub fn worker() -> Template {
        Template {
            name: WORKER_NAME.to_owned(),
            description: WORKER_DESCRIPTION.to_owned(),
            model: None,
            effort: None,
            context: DEFAULT_CONTEXT,
            prompt: WORKER_PROMPT.to_owned(),
        }
    }
}

/// Registry holding only the built-in `worker` template.
#[must_use]
pub fn default_templates() -> Vec<Template> {
    vec![Template::worker()]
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

/// Parse one template file: YAML-ish frontmatter between `---` lines plus
/// the markdown body. `description` is required (it is listed in the
/// agent_prompt preset list); `model`, `effort` and `context`
/// (fresh|fork, default fresh) are optional. Unknown keys (including a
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
        name: name.to_owned(),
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

/// Load the template registry: the built-in `worker` template first
/// (always present; it cannot be disabled), then `*.md` files from the
/// global agents dir, then from the project agents dir (same-name
/// templates in a later dir replace earlier ones, so a `worker.md` file
/// template overrides the built-in). Invalid files are skipped.
#[must_use]
pub fn load_templates(
    global_agents_dir: Option<&Path>,
    project_agents_dir: &Path,
) -> Vec<Template> {
    let mut templates = vec![Template::worker()];
    if let Some(dir) = global_agents_dir {
        load_dir(&mut templates, dir);
    }
    load_dir(&mut templates, project_agents_dir);
    templates
}
