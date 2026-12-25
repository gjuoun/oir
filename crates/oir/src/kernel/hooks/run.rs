use serde_json::{Map, Value, json};

use crate::kernel::rules::Effect;
use crate::kernel::types::PermissionMode;

use super::first_line;
use super::shell::{apply_result, run_shell};
use super::types::{HookCtx, HookEvent, HookOutcome, HookSpec, PLUGIN_HOOK, any, matches};

/// Runs every hook for event; answer is the merged object ({} when no hook
/// said anything). Never fails: a broken hook becomes a notice and is
/// skipped. Plugin hooks run first, then matching shell hooks in config
/// order. A deny/block stops the chain.
pub async fn run_hooks(
    specs: &[HookSpec],
    event: HookEvent,
    payload: &Value,
    tool: &str,
    ctx: &HookCtx<'_>,
) -> HookOutcome {
    let mut merged = Map::new();
    let mut notices = Vec::new();
    let mut stopped = false;
    let mut payload = payload.clone();
    if let Some(plugin) = PLUGIN_HOOK.get()
        && let Some(answer) = plugin(event, &payload, tool)
    {
        merge(&mut merged, &mut payload, &answer, &mut stopped);
    }
    if !stopped {
        for spec in specs {
            if spec.event != event || !matches(spec, tool) {
                continue;
            }
            if !spec.trusted && !approve(spec, ctx, &mut notices) {
                continue;
            }
            let payload_text = payload.to_string();
            let res = run_shell(spec, event, &payload, tool, ctx, &payload_text).await;
            apply_result(
                &mut merged,
                &mut payload,
                &mut stopped,
                &mut notices,
                event,
                spec,
                &res,
            );
            if stopped {
                break;
            }
        }
    }
    HookOutcome {
        answer: Value::Object(merged),
        notices,
    }
}

/// Fire-and-forget notification hooks (approval waiting, turn finished).
/// The answer is ignored; notices are returned for the caller to surface.
pub async fn notify(
    specs: &[HookSpec],
    kind: &str,
    message: &str,
    ctx: &HookCtx<'_>,
) -> HookOutcome {
    if !any(specs, HookEvent::Notification) {
        return HookOutcome::empty();
    }
    let payload = json!({
        "kind": kind,
        "message": message,
        "session_id": ctx.session_id,
    });
    run_hooks(specs, HookEvent::Notification, &payload, "", ctx).await
}

/// A project's shared hooks run only when approved: a trusted hook(...)
/// allow rule, yolo mode, or (without a prompter) never. Rules are checked
/// before the mode, mirroring oi approve().
fn approve(spec: &HookSpec, ctx: &HookCtx<'_>, notices: &mut Vec<String>) -> bool {
    let cmd = spec.command.trim();
    let mut allowed = false;
    for rule in &ctx.rules.rules {
        if rule.tool != "hook" {
            continue;
        }
        if let Some(rule_spec) = &rule.spec
            && rule_spec != cmd
        {
            continue;
        }
        match rule.effect {
            Effect::Deny => {
                notices.push(format!(
                    "hook not run (denied by rule {}): {}",
                    rule.text,
                    first_line(cmd, 120)
                ));
                return false;
            }
            Effect::Allow => {
                if rule.trusted {
                    allowed = true;
                }
            }
            Effect::Ask => {}
        }
    }
    if allowed {
        return true;
    }
    if ctx.mode == PermissionMode::ReadOnly {
        notices.push(format!(
            "project hook not run in read-only mode: {}",
            first_line(cmd, 120)
        ));
        return false;
    }
    if ctx.mode == PermissionMode::Yolo {
        return true;
    }
    notices.push(format!("hook skipped: {}", first_line(cmd, 120)));
    false
}

/// Folds one answer object into the merged result (oi Run.merge).
pub(super) fn merge(
    merged: &mut Map<String, Value>,
    payload: &mut Value,
    v: &Value,
    stopped: &mut bool,
) {
    let Some(obj) = v.as_object() else {
        return;
    };
    for key in ["context", "append", "continue"] {
        if let Some(add) = obj
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let prev = merged.get(key).and_then(Value::as_str).unwrap_or("");
            let joined = if prev.is_empty() {
                add.to_owned()
            } else {
                format!("{prev}\n{add}")
            };
            merged.insert(key.to_owned(), Value::String(joined));
        }
    }
    for key in ["deny", "block"] {
        if let Some(s) = obj
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            && merged
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .is_empty()
        {
            merged.insert(key.to_owned(), Value::String(s.to_owned()));
            *stopped = true;
        }
    }
    if let Some(c) = obj.get("content")
        && c.is_string()
    {
        merged.insert("content".to_owned(), c.clone());
    }
    if let Some(input) = obj.get("input")
        && input.is_object()
    {
        merged.insert("input".to_owned(), input.clone());
        if let Some(p) = payload.as_object_mut() {
            p.insert("input".to_owned(), input.clone());
        }
    }
}
