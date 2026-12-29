use crate::kernel::store::SessionInfo;

use super::error::SubagentError;
use super::profile::Context;
use super::request::AgentRequest;
use super::template::{Template, lookup_template, template_names};

fn ephemeral_template(name: &str) -> Template {
    Template {
        name: name.to_owned(),
        description: String::new(),
        model: None,
        effort: None,
        context: Context::Fresh,
        tools: None,
        prompt: String::new(),
    }
}

pub(super) fn resolve_template(
    request: &AgentRequest,
    templates: &[Template],
    resumed: Option<&SessionInfo>,
) -> Result<Template, SubagentError> {
    if let Some(info) = resumed {
        // Resume inherits the preset the job was started with, even
        // if that template file has since been removed.
        let agent = if info.agent.is_empty() {
            &request.preset
        } else {
            &info.agent
        };
        return Ok(lookup_template(templates, agent)
            .cloned()
            .unwrap_or_else(|| ephemeral_template(agent)));
    }
    lookup_template(templates, &request.preset)
        .cloned()
        .ok_or_else(|| {
            let mut known = template_names(templates);
            if known.is_empty() {
                known.push("none".to_owned());
            }
            SubagentError::UnknownPreset {
                found: request.preset.clone(),
                known: known.join(", "),
            }
        })
}
