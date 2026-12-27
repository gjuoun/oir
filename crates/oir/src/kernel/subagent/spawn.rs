use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::kernel::config::Subagents;
use crate::kernel::store::{AppendOptions, Event, SessionInfo, SessionOptions, Store};
use crate::kernel::types::kind;

use super::error::SubagentError;
use super::limits::Limits;
use super::payload::spawn_payload;
use super::profile::{Context, NAME};
use super::request::{AgentAction, AgentRequest, parse_agent_request};
use super::template::{Template, lookup_template, normalize_name, template_names};
use super::{KIND_SPAWN, PROMPT_NAME};

/// A prepared spawn (or resume): the subagent job session exists (and,
/// for a new fork job, is seeded); the turn loop only has to run its turn.
#[derive(Debug, Clone)]
pub struct SpawnPlan {
    pub job_id: String,
    pub request: AgentRequest,
    /// Resolved preset template (drives model, effort, and the job system body).
    pub template: Template,
    pub cwd: PathBuf,
    pub spawn_event_id: String,
    /// True when `job_id` continued an existing job instead of
    /// creating a new session.
    pub resumed: bool,
}

/// Validate limits/preset, record the parent agent_spawn event, create
/// the job session, and seed a fork job. With `job_id`, continues that
/// existing job instead. Blocking; async callers offload to a thread.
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

/// Detached spawn for codemode inner agent calls: the job session is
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
        prompt: String::new(),
    }
}

fn resolve_template(
    request: &AgentRequest,
    templates: &[Template],
    resumed: Option<&SessionInfo>,
) -> Result<Template, SubagentError> {
    if let Some(info) = resumed {
        // Resume inherits the preset the job was started with, even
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
            "only agent_prompt spawns a subagent job (steer/kill are handled by the turn loop)"
                .to_owned(),
        ));
    }
    // Resume: the session must exist and belong to this parent.
    let resumed_info: Option<SessionInfo> = match &request.job_id {
        Some(id) => {
            let info = store
                .get_session(id)?
                .ok_or_else(|| SubagentError::UnknownJob { found: id.clone() })?;
            if info.parent_session != parent_sid {
                return Err(SubagentError::NotAJob { found: id.clone() });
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
            job_id: info.id.clone(),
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
    let job_id = store.new_session_id()?;
    let spawn_id = if detached {
        String::new()
    } else {
        store
            .append(
                parent_sid,
                KIND_SPAWN,
                &spawn_payload(
                    call_id,
                    &job_id,
                    &name,
                    &template.description,
                    request.context,
                    effective_model,
                ),
                AppendOptions::default(),
            )?
            .id
    };
    let cwd = parent_cwd.to_path_buf();
    let head = fork_event.as_ref().map_or_default(|e| e.id.clone());
    let title: String = request
        .task
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .take(60)
        .collect();
    store.create_session(
        &cwd.to_string_lossy(),
        SessionOptions {
            id: Some(job_id.clone()),
            parent_session: parent_sid.to_owned(),
            spawn_event: spawn_id.clone(),
            agent: name.clone(),
            head,
            title,
        },
    )?;
    if let Some(ev) = &fork_event {
        let text = format!(
            "You are now a forked subagent job ({name}) handling this call. Everything above is shared history; the parent continues without you and sees only your final message, which becomes this call's result. Your task:\n\n{}",
            request.task
        );
        store.append(
            &job_id,
            kind::TOOL_RESULT,
            &json!({"tool_use_id": call_id, "name": PROMPT_NAME, "content": text, "is_error": false})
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
                    &job_id,
                    kind::TOOL_RESULT,
                    &json!({"tool_use_id": id, "name": name_attr, "content": "(handled by the parent; not visible to you)", "is_error": false})
                        .to_string(),
                    AppendOptions::default(),
                )?;
            }
        }
    }
    Ok(SpawnPlan {
        job_id,
        request,
        template,
        cwd,
        spawn_event_id: spawn_id,
        resumed: false,
    })
}
