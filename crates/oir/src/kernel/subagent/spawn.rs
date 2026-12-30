use crate::kernel::catalog::{ModelResolver, ResolvedModel};
use crate::kernel::config::Subagents;
use crate::kernel::store::{AppendOptions, Event, SessionInfo, SessionOptions, Store};
use crate::kernel::types::kind;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

use super::error::SubagentError;
use super::limits::Limits;
use super::payload::spawn_payload;
use super::profile::Context;
use super::request::{AgentAction, AgentRequest, parse_agent_request, resolve_workdir};
use super::spawn_template::resolve_template;
use super::template::Template;
use super::{KIND_SPAWN, PROMPT_NAME};

/// A prepared spawn (or resume): the subagent job session exists (and,
/// for a new fork job, is seeded); the turn loop only has to run its turn.
#[derive(Debug, Clone)]
pub struct SpawnPlan {
    pub job_id: String,
    pub request: AgentRequest,
    /// Resolved preset template (drives model, effort, and the job system body).
    pub template: Template,
    /// The template's `model:` resolved at spawn (OIR-174); `None` when
    /// the template declares no model (child keeps the parent spec).
    pub resolved: Option<ResolvedModel>,
    pub cwd: PathBuf,
    pub spawn_event_id: Option<i64>,
    /// True when `job_id` continued an existing job instead of
    /// creating a new session.
    pub resumed: bool,
    pub name: String,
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
    resolver: Option<&ModelResolver>,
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
        resolver,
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
    resolver: Option<&ModelResolver>,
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
        resolver,
        true,
    )
}

/// Resolve the template's `model:` before any store write (OIR-174):
/// no model -> `None` (child keeps the parent spec); a model the
/// resolver cannot resolve -> explicit error, never a silent fallback.
fn resolve_template_model(
    template: &Template,
    resolver: Option<&ModelResolver>,
) -> Result<Option<ResolvedModel>, SubagentError> {
    let Some(id) = template.model.as_deref() else {
        return Ok(None);
    };
    let fail = |reason: String| SubagentError::UnresolvableModel {
        template: template.name.clone(),
        model: id.to_owned(),
        reason,
    };
    let resolver = resolver.ok_or_else(|| fail("no model resolver configured".to_owned()))?;
    resolver(id).map(Some).map_err(fail)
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
    resolver: Option<&ModelResolver>,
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
            Some(info)
        }
        None => None,
    };
    let template = resolve_template(&request, templates, resumed_info.as_ref())?;
    let template_model = resolve_template_model(&template, resolver)?;
    if let Some(info) = &resumed_info {
        let cwd = if info.cwd.is_empty() {
            parent_cwd.to_path_buf()
        } else {
            PathBuf::from(&info.cwd)
        };
        return Ok(SpawnPlan {
            job_id: info.id.clone(),
            spawn_event_id: info.spawn_event,
            request,
            template,
            resolved: template_model,
            cwd,
            resumed: true,
            name: info.name.clone(),
        });
    }
    // Validate workdir before any store writes; resume returned above.
    let cwd = resolve_workdir(parent_cwd, request.workdir.as_deref())?;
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
    let spawn_id: Option<i64> = if detached {
        None
    } else {
        Some(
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
                    AppendOptions {
                        job_status: Some("running".to_owned()),
                        job_name: request.name.clone().unwrap_or_else(|| name.clone()),
                        ..AppendOptions::default()
                    },
                )?
                .id,
        )
    };
    let head = fork_event.as_ref().map(|e| e.id);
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
            spawn_event: spawn_id,
            agent: name.clone(),
            head,
            title,
            name: request.name.clone().unwrap_or_default(),
            model: template
                .model
                .clone()
                .unwrap_or_else(|| effective_model.to_owned()),
            effort: template.effort.clone().unwrap_or_default(),
        },
    )?;
    let job_name = request.name.clone().unwrap_or_default();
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
        resolved: template_model,
        cwd,
        spawn_event_id: spawn_id,
        resumed: false,
        name: job_name,
    })
}
