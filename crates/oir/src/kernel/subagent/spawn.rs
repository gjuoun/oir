use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::kernel::config::Subagents;
use crate::kernel::store::{AppendOptions, Event, SessionOptions, Store};
use crate::kernel::types::kind;

use super::error::SubagentError;
use super::limits::Limits;
use super::payload::spawn_payload;
use super::profile::{Context, KIND_SPAWN, TOOL_NAME};
use super::request::{SpawnRequest, new_child_id, parse_spawn_request, profile_instructions};

/// A prepared spawn: the child session exists (and, for fork, is
/// seeded); the turn loop only has to run the child's turn.
#[derive(Debug, Clone)]
pub struct SpawnPlan {
    pub child_id: String,
    pub request: SpawnRequest,
    pub cwd: PathBuf,
    pub worktree_path: String,
    pub worktree_base: String,
    pub spawn_event_id: String,
}

/// Real git runner seam: run the argv (including "git") and return
/// trimmed stdout on success. Tests inject a fake instead.
pub fn git_runner(args: &[&str]) -> Option<String> {
    let (prog, rest) = args.split_first()?;
    let out = std::process::Command::new(prog).args(rest).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_owned(),
    )
}

/// Create a git worktree for a child (oi makeWorktree), through the
/// injected runner. Returns (path, base).
pub fn make_worktree(
    cwd: &Path,
    data_dir: &Path,
    child_id: &str,
    runner: &mut dyn FnMut(&[&str]) -> Option<String>,
) -> Result<(String, String), SubagentError> {
    let cwd_s = cwd.to_string_lossy().into_owned();
    let top = runner(&["git", "-C", &cwd_s, "rev-parse", "--show-toplevel"]).ok_or_else(|| {
        SubagentError::Worktree("the working directory is not inside a git repository".to_owned())
    })?;
    let top = top.trim().to_owned();
    let base = runner(&["git", "-C", &top, "rev-parse", "HEAD"]).ok_or_else(|| {
        SubagentError::Worktree("the working directory is not inside a git repository".to_owned())
    })?;
    let base = base.trim().to_owned();
    let dir = data_dir
        .join("worktrees")
        .join(Path::new(&top).file_name().unwrap_or_default());
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(child_id);
    let path_s = path.to_string_lossy().into_owned();
    let branch = format!("oir/{child_id}");
    runner(&[
        "git", "-C", &top, "worktree", "add", "-q", "-b", &branch, &path_s, &base,
    ])
    .ok_or_else(|| SubagentError::Worktree("git worktree add failed".to_owned()))?;
    Ok((path_s, base))
}

/// Validate limits/profile, optionally create the worktree, record the
/// parent agent_spawn event, create the child session, and seed a fork
/// child with its task tool_result plus sibling placeholders.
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
    data_dir: &Path,
    model: &str,
    worktree_runner: &mut dyn FnMut(&[&str]) -> Option<String>,
) -> Result<SpawnPlan, SubagentError> {
    limits.check_spawn(mode, depth, true)?;
    let request = parse_spawn_request(input)?;
    let profile = request.profile.clone();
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
    let child_id = new_child_id();
    let (worktree_path, worktree_base) = if request.worktree {
        make_worktree(parent_cwd, data_dir, &child_id, worktree_runner)?
    } else {
        (String::new(), String::new())
    };
    let spawn_ev = store.append(
        parent_sid,
        KIND_SPAWN,
        &spawn_payload(
            call_id,
            &child_id,
            profile.name,
            &request.description,
            request.context,
            request.background,
            &worktree_path,
            model,
        ),
        AppendOptions::default(),
    )?;
    let cwd = if worktree_path.is_empty() {
        parent_cwd.to_path_buf()
    } else {
        PathBuf::from(&worktree_path)
    };
    let head = fork_event.as_ref().map_or_default(|e| e.id.clone());
    store.create_session(
        &cwd.to_string_lossy(),
        SessionOptions {
            id: Some(child_id.clone()),
            parent_session: parent_sid.to_owned(),
            spawn_event: spawn_ev.id.clone(),
            agent: profile.name.to_owned(),
            head,
            title: request.description.clone(),
        },
    )?;
    if let Some(ev) = &fork_event {
        let instructions = profile_instructions(&profile, request.output_schema.as_ref());
        let mut text = format!(
            "You are now a forked sub-agent ({}) handling this call. Everything above is shared history; the parent continues without you and sees only your final message, which becomes this call's result. Step budget: {} steps. Your task:\n\n{}",
            profile.name, profile.max_steps, request.task
        );
        if !profile.body.is_empty() {
            text.push_str("\n\nInstructions for this agent type:\n");
            text.push_str(profile.body);
        }
        if request.output_schema.is_some() {
            text.push_str("\n\n");
            text.push_str(&instructions);
        }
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
                let name = blk.get("name").and_then(Value::as_str).unwrap_or("");
                store.append(
                    &child_id,
                    kind::TOOL_RESULT,
                    &json!({"tool_use_id": id, "name": name, "content": "(handled by the parent agent; not visible to you)", "is_error": false})
                        .to_string(),
                    AppendOptions::default(),
                )?;
            }
        }
    }
    Ok(SpawnPlan {
        child_id,
        request,
        cwd,
        worktree_path,
        worktree_base,
        spawn_event_id: spawn_ev.id,
    })
}
