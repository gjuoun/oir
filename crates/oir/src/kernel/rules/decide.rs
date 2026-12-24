use std::path::Path;

use globset::GlobBuilder;
use serde_json::Value;

use super::parse::{
    command_matches, has_file_redirect, has_substitution, parse, split_command, wildcard,
};
use super::shell::broad_shell;
use super::types::{Call, Effect, Kind, Rule, Rules};

impl Rules {
    /// 添加规则；相同 effect + text 去重。
    pub fn add(&mut self, rule: Rule) {
        if self
            .rules
            .iter()
            .any(|r| r.effect == rule.effect && r.text == rule.text)
        {
            return;
        }
        self.rules.push(rule);
    }

    /// 从配置的 permissions 对象添加规则。非法规则返回其原文。
    pub fn add_config(
        &mut self,
        value: &Value,
        trusted: bool,
        base: Option<&Path>,
    ) -> Result<(), String> {
        let Some(obj) = value.as_object() else {
            return Err("permissions must be an object of allow/ask/deny lists".to_string());
        };
        for (key, effect) in [
            ("allow", Effect::Allow),
            ("ask", Effect::Ask),
            ("deny", Effect::Deny),
        ] {
            let Some(raw) = obj.get(key) else {
                continue;
            };
            let Some(items) = raw.as_array() else {
                return Err(format!("permissions.{key} must be an array"));
            };
            for item in items {
                let Some(text) = item.as_str() else {
                    return Err("permission rules must be strings".to_string());
                };
                let expanded = if let Some(base) = base {
                    let cwd = base.to_string_lossy();
                    if cwd.is_empty() {
                        text.to_string()
                    } else {
                        absolutize(text, &cwd)
                    }
                } else {
                    text.to_string()
                };
                let mut rule = parse(effect, &expanded).map_err(|_| text.to_string())?;
                rule.trusted = trusted;
                self.add(rule);
            }
        }
        Ok(())
    }

    /// 对调用应用最强的规则。
    pub fn decide(&self, call: &Call<'_>) -> Option<&Rule> {
        self.decide_with(call, false)
    }

    /// auto 模式使用：忽略宽泛的 shell allow 规则，避免跳过 reviewer。
    pub fn decide_reviewed(&self, call: &Call<'_>) -> Option<&Rule> {
        self.decide_with(call, true)
    }

    fn decide_with(&self, call: &Call<'_>, skip_broad: bool) -> Option<&Rule> {
        let mut best: Option<&Rule> = None;
        for rule in &self.rules {
            if skip_broad && rule.effect == Effect::Allow && broad_shell(rule) {
                continue;
            }
            if !applies(rule, call) {
                continue;
            }
            if best.is_none_or(|b| rank(rule.effect) > rank(b.effect)) {
                best = Some(rule);
            }
            if rule.effect == Effect::Deny {
                return Some(rule);
            }
        }
        if let Some(chosen) = best
            && chosen.effect == Effect::Allow
            && call.kind == Kind::Shell
            && !self.shell_allowed(call, skip_broad)
        {
            return None;
        }
        best
    }

    fn shell_allowed(&self, call: &Call<'_>, skip_broad: bool) -> bool {
        if has_substitution(call.subject) {
            return false;
        }
        let parts = split_command(call.subject);
        if parts.is_empty() {
            return false;
        }
        'parts: for part in parts {
            if has_file_redirect(part) {
                return false;
            }
            for rule in &self.rules {
                if rule.effect != Effect::Allow || !tool_matches(&rule.tool, call.tool) {
                    continue;
                }
                if skip_broad && broad_shell(rule) {
                    continue;
                }
                match &rule.spec {
                    None => continue 'parts,
                    Some(spec) if command_matches(spec, part) => continue 'parts,
                    Some(_) => {}
                }
            }
            return false;
        }
        true
    }
}

fn rank(effect: Effect) -> u8 {
    match effect {
        Effect::Allow => 0,
        Effect::Ask => 1,
        Effect::Deny => 2,
    }
}

fn tool_matches(rule_tool: &str, tool: &str) -> bool {
    if wildcard(rule_tool, tool) {
        return true;
    }
    if rule_tool == "edit" && tool == "write" {
        return true;
    }
    false
}

fn applies(rule: &Rule, call: &Call<'_>) -> bool {
    if !tool_matches(&rule.tool, call.tool) {
        return false;
    }
    let Some(spec) = rule.spec.as_deref() else {
        return true;
    };
    match call.kind {
        Kind::Shell => {
            if command_matches(spec, call.subject) {
                return true;
            }
            if rule.effect == Effect::Allow {
                return false;
            }
            split_command(call.subject)
                .into_iter()
                .any(|part| command_matches(spec, part))
        }
        Kind::Path => path_matches(spec, call),
        Kind::Url => {
            let Some(domain) = spec.strip_prefix("domain:") else {
                return false;
            };
            let Some(host) = host_of(call.subject) else {
                return false;
            };
            host_matches(domain, &host)
        }
        Kind::Other => false,
    }
}

fn path_matches(spec: &str, call: &Call<'_>) -> bool {
    let mut pattern = if let Some(rest) = spec.strip_prefix("~/") {
        format!("{}/{}", call.home.trim_end_matches(['/', '\\']), rest)
    } else if !Path::new(spec).is_absolute() {
        let rel = spec.strip_prefix("./").unwrap_or(spec);
        format!("{}/{}", call.cwd.trim_end_matches(['/', '\\']), rel)
    } else {
        spec.to_string()
    };
    let mut subject = call.subject.to_string();
    if cfg!(windows) {
        pattern = pattern.replace('\\', "/");
        subject = subject.replace('\\', "/");
    }
    let case_insensitive = cfg!(any(target_os = "macos", target_os = "windows"));
    let Ok(glob) = GlobBuilder::new(&pattern)
        .case_insensitive(case_insensitive)
        .literal_separator(true)
        .build()
    else {
        return false;
    };
    glob.compile_matcher().is_match(subject.as_str())
}

pub(super) fn host_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() {
        return None;
    }
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(after_bracket) = host_port.strip_prefix('[') {
        after_bracket.split(']').next()?
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    let host = host.trim_matches(['[', ']']);
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

fn host_matches(pattern_in: &str, host: &str) -> bool {
    let pattern = pattern_in.strip_prefix("*.").unwrap_or(pattern_in);
    let p = pattern.to_ascii_lowercase();
    let h = host.to_ascii_lowercase();
    h == p || h.ends_with(&format!(".{p}"))
}

/// 把相对路径规则按 cwd 变成绝对规则（用于保存到某个项目目录的规则）。
pub fn absolutize(text: &str, cwd: &str) -> String {
    let Ok(rule) = parse(Effect::Allow, text) else {
        return text.to_string();
    };
    let Some(spec) = rule.spec.as_deref() else {
        return text.to_string();
    };
    let path_tool = matches!(rule.tool.as_str(), "read" | "write" | "edit");
    if !path_tool || Path::new(spec).is_absolute() || spec.starts_with("~/") {
        return text.to_string();
    }
    let rel = spec.strip_prefix("./").unwrap_or(spec);
    format!(
        "{}({}/{})",
        rule.tool,
        cwd.trim_end_matches(['/', '\\']),
        rel
    )
}
