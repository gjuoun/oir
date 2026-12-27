use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::kernel::config::Subagents;
use crate::kernel::store::{AppendOptions, Event, SessionInfo, SessionOptions, Store};
use crate::kernel::types::kind;

use super::error::SubagentError;
use super::limits::Limits;
use super::payload::spawn_payload;
use super::profile::{Context, NAME};
use super::request::{AgentAction, AgentRequest, new_child_id, parse_agent_request};
use super::template::{Template, lookup_template, normalize_name, template_names};
use super::{KIND_SPAWN, TOOL_NAME};

/// A prepared spawn (or resume): the child session exists (and, for a new
/// fork child, is seeded); the turn loop only has to run the child's turn.
#[derive(Debug, Clone)]
pub struct SpawnPlan {
    pub child_id: String,
    pub request: AgentRequest,
    /// Resolved template (drives model, effort, and the child system body).
    pub template: Template,
    pub cwd: PathBuf,
    pub spawn_event_id: String,
    /// True when `child` continued an existing child instead of
    /// creating a new session.
    pub resumed: bool,
}

/// Validate limits/template, record the parent agent_spawn event, create
/// the child session, and seed a fork child with its task tool_result
/// plus sibling placeholders. With `child` in the input, continues
/// that existing child session instead (no new session or spawn event).
/// Blocking: async callers offload this to a blocking thread
/// (turn/subagent.rs spawn_agent).
#[allow(clippy::too_many_arguments)]
pub fn prepare_spawn(
    store: &mut Store,
    parent_sid: &str,
    parent_cwd: &Path,
    call_id: &str,
    input: &Value,
    parent_head: &[Event],
    mode: Subagents,
    depth: u8,
    limits: &Limits,
    model: &str,
    templates: &[Template],
) -> Result<SpawnPlan, SubagentError> {
    prepare_spawn_mode(
        store,
        parent_sid,
        parent_cwd,
        call_id,
        input,
        parent_head,
        mode,
        depth,
        limits,
        model,
        templates,
        false,
    )
}

/// Detached spawn for codemode inner agent calls: the child session is
/// created (parent_session set, spawn_event empty) and fork seeding still
/// happens, but no `agent_spawn` event is appended to the parent.
#[allow(clippy::too_many_arguments)]
pub fn prepare_spawn_detached(
    store: &mut Store,
    parent_sid: &str,
    parent_cwd: &Path,
    call_id: &str,
    input: &Value,
    parent_head: &[Event],
    mode: Subagents,
    depth: u8,
    limits: &Limits,
    model: &str,
    templates: &[Template],
) -> Result<SpawnPlan, SubagentError> {
    prepare_spawn_mode(
        store,
        parent_sid,
        parent_cwd,
        call_id,
        input,
        parent_head,
        mode,
        depth,
        limits,
        model,
        templates,
        true,
    )
}

fn ephemeral_template(name: &str) -> Template {
    Template {
        name: normalize_name(name),
        description: String::new(),
        model: None,
        effort: None,
        context: Context::Fresh,
        background: true,
        prompt: String::new(),
    }
}

fn resolve_template(
    request: &AgentRequest,
    templates: &[Template],
    resumed: Option<&SessionInfo>,
) -> Result<Template, SubagentError> {
    if let Some(info) = resumed {
        // Resume inherits the template the child was started with, even
        // if that template file has since been removed.
        let agent = if info.agent.is_empty() {
            NAME
        } else {
            &info.agent
        };
        return Ok(lookup_template(templates, agent)
            .cloned()
            .unwrap_or_else(|| ephemeral_template(agent)));
    }
    lookup_template(templates, &request.subagent)
        .cloned()
        .ok_or_else(|| {
            let mut known = template_names(templates);
            if known.is_empty() {
                known.push("none".to_owned());
            }
            SubagentError::UnknownProfile {
                found: request.subagent.clone(),
                known: known.join(", "),
            }
        })
}

#[allow(clippy::too_many_arguments, clippy::trivially_copy_pass_by_ref)]
fn prepare_spawn_mode(
    store: &mut Store,
    parent_sid: &str,
    parent_cwd: &Path,
    call_id: &str,
    input: &Value,
    parent_head: &[Event],
    mode: Subagents,
    depth: u8,
    limits: &Limits,
    model: &str,
    templates: &[Template],
    detached: bool,
) -> Result<SpawnPlan, SubagentError> {
    let request = parse_agent_request(input, templates)?;
    if request.action != AgentAction::Prompt {
        return Err(SubagentError::Store(
            "action kill does not spawn a child (handled by the turn loop)".to_owned(),
        ));
    }
    // Resume: the session must exist and belong to this parent.
    let resumed_info: Option<SessionInfo> = match &request.child {
        Some(id) => {
            let info = store
                .get_session(id)?
                .ok_or_else(|| SubagentError::UnknownChild { found: id.clone() })?;
            if info.parent_session != parent_sid {
                return Err(SubagentError::NotAChild { found: id.clone() });
            }
            if mode == Subagents::Off {
                return Err(SubagentError::Disabled);
            }
            Some(info)
        }
        None => None,
    };
    let template = resolve_template(&request, templates, resumed_info.as_ref())?;
    if let Some(info) = &resumed_info {
        let cwd = if info.cwd.is_empty() {
            parent_cwd.to_path_buf()
        } else {
            PathBuf::from(&info.cwd)
        };
        return Ok(SpawnPlan {
            child_id: info.id.clone(),
            spawn_event_id: info.spawn_event.clone(),
            request,
            template,
            cwd,
            resumed: true,
        });
    }
    if templates.is_empty() {
        return Err(SubagentError::NoSubagents);
    }
    limits.check_spawn(mode, depth, true)?;
    // Resolve the fork anchor before appending anything to the parent.
    let fork_event: Option<Event> = if request.context == Context::Fork {
        let ev = parent_head
            .iter()
            .rev()
            .find(|e| e.kind == kind::ASSISTANT)
            .cloned()
            .ok_or_else(|| {
                SubagentError::Store("fork requires a parent assistant event".to_owned())
            })?;
        Some(ev)
    } else {
        None
    };
    let effective_model = template.model.as_deref().unwrap_or(model);
    let name = template.name.clone();
    let child_id = new_child_id();
    let spawn_id = if detached {
        String::new()
    } else {
        store
            .append(
                parent_sid,
                KIND_SPAWN,
                &spawn_payload(
                    call_id,
                    &child_id,
                    &name,
                    &request.description,
                    request.context,
                    request.background,
                    effective_model,
                ),
                AppendOptions::default(),
            )?
            .id
    };
    let cwd = parent_cwd.to_path_buf();
    let head = fork_event.as_ref().map_or_default(|e| e.id.clone());
    store.create_session(
        &cwd.to_string_lossy(),
        SessionOptions {
            id: Some(child_id.clone()),
            parent_session: parent_sid.to_owned(),
            spawn_event: spawn_id.clone(),
            agent: name.clone(),
            head,
            title: request.description.clone(),
        },
    )?;
    if let Some(ev) = &fork_event {
        let text = format!(
            "You are now a forked sub-agent ({name}) handling this call. Everything above is shared history; the parent continues without you and sees only your final message, which becomes this call's result. Your task:\n\n{}",
            request.task
        );
        store.append(
            &child_id,
            kind::TOOL_RESULT,
            &json!({"tool_use_id": call_id, "name": TOOL_NAME, "content": text, "is_error": false})
                .to_string(),
            AppendOptions::default(),
        )?;
        if let Ok(v) = serde_json::from_str::<Value>(&ev.payload)
            && let Some(content) = v.get("content").and_then(Value::as_array)
        {
            for blk in content {
                if blk.get("type").and_then(Value::as_str) != Some("tool_use") {
                    continue;
                }
                let Some(id) = blk.get("id").and_then(Value::as_str) else {
                    continue;
                };
                if id == call_id {
                    continue;
                }
                let name_attr = blk.get("name").and_then(Value::as_str).unwrap_or("");
                store.append(
                    &child_id,
                    kind::TOOL_RESULT,
                    &json!({"tool_use_id": id, "name": name_attr, "content": "(handled by the parent agent; not visible to you)", "is_error": false})
                        .to_string(),
                    AppendOptions::default(),
                )?;
            }
        }
    }
    Ok(SpawnPlan {
        child_id,
        request,
        template,
        cwd,
        spawn_event_id: spawn_id,
        resumed: false,
    })
}
