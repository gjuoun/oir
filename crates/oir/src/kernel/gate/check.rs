use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::kernel::rules::{self, Call, Effect, Kind};
use crate::kernel::types::{Decision, PermissionMode, ToolClass, Verdict};

use super::ctx::{GateCtx, by_mode};
use super::paths::{canonical_path, has_path_prefix, is_protected, is_sensitive};

fn json_str<'a>(input: &'a Value, key: &str) -> &'a str {
    input.get(key).and_then(Value::as_str).unwrap_or("")
}

fn first_line(s: &str, max: usize) -> &str {
    let line = s.split('\n').next().unwrap_or("");
    if line.len() <= max {
        return line;
    }
    let mut cut = max;
    while cut > 0 && !line.is_char_boundary(cut) {
        cut -= 1;
    }
    &line[..cut]
}

fn rel_to_cwd(cwd: &Path, abs: &Path) -> PathBuf {
    match abs.strip_prefix(cwd) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.to_path_buf(),
        _ => abs.to_path_buf(),
    }
}

fn in_write_roots(ctx: &GateCtx, cwd: &Path, home: &Path, abs: &Path) -> bool {
    ctx.write_roots.iter().any(|root| {
        let root = canonical_path(cwd, home, root.as_path());
        has_path_prefix(abs, &root)
    })
}

fn by_rules(
    ctx: &GateCtx,
    call: &Call<'_>,
    default: Decision,
    summary: &str,
    deny_ask_only: bool,
) -> Verdict {
    let rule = if default == Decision::Review {
        ctx.rules.decide_reviewed(call)
    } else {
        ctx.rules.decide(call)
    };
    let mut verdict = Verdict {
        decision: default,
        reason: String::new(),
        summary: summary.to_string(),
        suggest: Vec::new(),
    };
    if let Some(rule) = rule {
        match rule.effect {
            Effect::Deny => {
                return Verdict {
                    decision: Decision::Deny,
                    reason: format!("denied by permission rule {}", rule.text),
                    summary: summary.to_string(),
                    suggest: Vec::new(),
                };
            }
            Effect::Ask => verdict.decision = Decision::Ask,
            Effect::Allow => {
                if !deny_ask_only {
                    verdict.decision = Decision::Allow;
                }
            }
        }
    }
    if verdict.decision == Decision::Ask {
        verdict.suggest = rules::suggest(call);
    }
    verdict
}

/// 决策一次工具调用。
pub fn check(ctx: &GateCtx, class: ToolClass, name: &str, input: &Value) -> Verdict {
    let cwd = canonical_path(&ctx.cwd, &ctx.home, &ctx.cwd);
    let home = canonical_path(&ctx.cwd, &ctx.home, &ctx.home);
    let cwd_s = cwd.to_string_lossy();
    let home_s = home.to_string_lossy();
    match class {
        ToolClass::Read => {
            let abs = canonical_path(&cwd, &home, Path::new(json_str(input, "path")));
            let summary = format!("{name} {}", rel_to_cwd(&cwd, &abs).display());
            if is_sensitive(&home, &abs) {
                return Verdict {
                    decision: Decision::Deny,
                    reason: format!(
                        "reading {} is blocked by policy (credential store)",
                        abs.display()
                    ),
                    summary,
                    suggest: Vec::new(),
                };
            }
            let abs_s = abs.to_string_lossy();
            let call = Call {
                tool: name,
                kind: Kind::Path,
                subject: abs_s.as_ref(),
                cwd: cwd_s.as_ref(),
                home: home_s.as_ref(),
            };
            by_rules(ctx, &call, Decision::Allow, &summary, true)
        }
        ToolClass::Write => {
            let abs = canonical_path(&cwd, &home, Path::new(json_str(input, "path")));
            let summary = format!("{name} {}", rel_to_cwd(&cwd, &abs).display());
            if ctx.mode == PermissionMode::ReadOnly {
                return Verdict {
                    decision: Decision::Deny,
                    reason: "the session is read-only".to_string(),
                    summary,
                    suggest: Vec::new(),
                };
            }
            if is_sensitive(&home, &abs) {
                return Verdict {
                    decision: Decision::Deny,
                    reason: format!("writing {} is blocked by policy", abs.display()),
                    summary,
                    suggest: Vec::new(),
                };
            }
            let abs_s = abs.to_string_lossy();
            let call = Call {
                tool: name,
                kind: Kind::Path,
                subject: abs_s.as_ref(),
                cwd: cwd_s.as_ref(),
                home: home_s.as_ref(),
            };
            if !in_write_roots(ctx, &cwd, &home, &abs) {
                return by_rules(ctx, &call, by_mode(ctx.mode), &summary, false);
            }
            let configured_dir = ctx
                .config_dir
                .as_deref()
                .map(|dir| canonical_path(&cwd, &home, dir));
            let protected = is_protected(&home, &abs)
                || configured_dir
                    .as_deref()
                    .is_some_and(|dir| has_path_prefix(&abs, dir));
            let default = if ctx.mode == PermissionMode::Auto && !protected {
                Decision::Allow
            } else {
                by_mode(ctx.mode)
            };
            by_rules(ctx, &call, default, &summary, false)
        }
        ToolClass::Shell => {
            let cmd = json_str(input, "command");
            let summary = if cmd.is_empty() {
                let action = json_str(input, "action");
                let job_id = json_str(input, "job_id");
                let mut parts = vec![name];
                if !action.is_empty() {
                    parts.push(action);
                }
                if !job_id.is_empty() {
                    parts.push(job_id);
                }
                parts.join(" ")
            } else {
                format!("bash: {}", first_line(cmd, 160))
            };
            if ctx.mode == PermissionMode::ReadOnly {
                return Verdict {
                    decision: Decision::Deny,
                    reason: "the session is read-only".to_string(),
                    summary,
                    suggest: Vec::new(),
                };
            }
            let call = Call {
                tool: name,
                kind: Kind::Shell,
                subject: cmd,
                cwd: cwd_s.as_ref(),
                home: home_s.as_ref(),
            };
            by_rules(ctx, &call, by_mode(ctx.mode), &summary, false)
        }
        ToolClass::Meta | ToolClass::Plugin => {
            let call = Call {
                tool: name,
                kind: Kind::Other,
                subject: "",
                cwd: cwd_s.as_ref(),
                home: home_s.as_ref(),
            };
            by_rules(ctx, &call, Decision::Allow, name, true)
        }
        ToolClass::Remote => {
            let args = serde_json::to_string(input).unwrap_or_default();
            let summary = format!("{name} {}", first_line(&args, 160));
            if ctx.mode == PermissionMode::ReadOnly {
                return Verdict {
                    decision: Decision::Deny,
                    reason: "the session is read-only".to_string(),
                    summary,
                    suggest: Vec::new(),
                };
            }
            let call = Call {
                tool: name,
                kind: Kind::Other,
                subject: "",
                cwd: cwd_s.as_ref(),
                home: home_s.as_ref(),
            };
            by_rules(ctx, &call, by_mode(ctx.mode), &summary, false)
        }
        ToolClass::Net => {
            let is_fetch = name == "web_fetch";
            let subject = if is_fetch {
                json_str(input, "url")
            } else {
                json_str(input, "query")
            };
            let summary = format!("{name} {}", first_line(subject, 160));
            let kind = if is_fetch { Kind::Url } else { Kind::Other };
            let call = Call {
                tool: name,
                kind,
                subject,
                cwd: cwd_s.as_ref(),
                home: home_s.as_ref(),
            };
            let default = if ctx.mode == PermissionMode::ReadOnly {
                Decision::Ask
            } else {
                by_mode(ctx.mode)
            };
            by_rules(
                ctx,
                &call,
                default,
                &summary,
                ctx.mode == PermissionMode::ReadOnly,
            )
        }
    }
}
