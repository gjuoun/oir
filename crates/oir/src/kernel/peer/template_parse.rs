//! Frontmatter value parsing helpers for peer templates (split from
//! template.rs for the 300-line gate).

use std::collections::BTreeMap;

pub(super) fn unquote(value: &str) -> String {
    let v = value.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        let inner = &v[1..v.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some(next) => out.push(next),
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        out
    } else if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        v[1..v.len() - 1].to_owned()
    } else {
        v.to_owned()
    }
}

/// Split on commas that are outside quotes; backslash escapes inside
/// double quotes do not close the quote. Empty trailing items are
/// dropped, so a trailing comma is allowed; a bare empty item in the
/// middle stays empty and is rejected by the callers.
fn split_top_level(inner: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in inner.chars() {
        if escaped {
            cur.push(c);
            escaped = false;
            continue;
        }
        match quote {
            Some(q) => {
                cur.push(c);
                if c == '\\' && q == '"' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
            }
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                cur.push(c);
            }
            None if c == ',' => parts.push(std::mem::take(&mut cur)),
            None => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur);
    }
    parts
}

pub(super) fn parse_command(name: &str, raw: &str) -> Result<Vec<String>, String> {
    let raw = raw.trim();
    let inner = raw
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| {
            format!("peer template {name:?}: command must be a flow list like [\"agy\", \"acp\"]")
        })?;
    let mut argv: Vec<String> = Vec::new();
    for item in split_top_level(inner) {
        if item.trim().is_empty() {
            return Err(format!(
                "peer template {name:?}: command has an empty element"
            ));
        }
        argv.push(unquote(&item));
    }
    if argv.is_empty() {
        return Err(format!("peer template {name:?}: command must not be empty"));
    }
    if argv[0].is_empty() {
        return Err(format!(
            "peer template {name:?}: command must name a program"
        ));
    }
    Ok(argv)
}

pub(super) fn parse_env(name: &str, raw: &str) -> Result<BTreeMap<String, String>, String> {
    let raw = raw.trim();
    if raw == "{}" {
        return Ok(BTreeMap::new());
    }
    let inner = raw
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .ok_or_else(|| {
            format!(
                "peer template {name:?}: env must be a flow map like {{KEY: \"value\"}} or {{}}"
            )
        })?;
    let mut env = BTreeMap::new();
    for pair in split_top_level(inner) {
        if pair.trim().is_empty() {
            continue;
        }
        let Some((key, value)) = split_key_value(&pair) else {
            return Err(format!(
                "peer template {name:?}: env entry {pair:?} is not KEY: VALUE"
            ));
        };
        let key = unquote(key);
        if key.trim().is_empty() {
            return Err(format!(
                "peer template {name:?}: env entry {pair:?} has an empty key"
            ));
        }
        env.insert(key, unquote(value));
    }
    Ok(env)
}

/// Split at the first colon outside quotes (escape-aware).
fn split_key_value(pair: &str) -> Option<(&str, &str)> {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in pair.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match quote {
            Some(q) => {
                if c == '\\' && q == '"' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
            }
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == ':' => return Some((&pair[..i], &pair[i + 1..])),
            None => {}
        }
    }
    None
}
