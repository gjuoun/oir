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

/// Split on commas that are outside single/double quotes.
fn split_top_level(inner: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for c in inner.chars() {
        match quote {
            Some(q) => {
                cur.push(c);
                if c == q {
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
    if !cur.trim().is_empty() || !parts.is_empty() {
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
    let argv: Vec<String> = split_top_level(inner)
        .iter()
        .map(|item| unquote(item))
        .filter(|item| !item.is_empty())
        .collect();
    if argv.is_empty() {
        return Err(format!("peer template {name:?}: command must not be empty"));
    }
    Ok(argv)
}

pub(super) fn parse_env(name: &str, raw: &str) -> Result<BTreeMap<String, String>, String> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "{}" {
        return Ok(BTreeMap::new());
    }
    let inner = raw
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .ok_or_else(|| {
            format!("peer template {name:?}: env must be a flow map like {{KEY: \"value\"}}")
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
        env.insert(unquote(key), unquote(value));
    }
    Ok(env)
}

/// Split at the first colon outside quotes.
fn split_key_value(pair: &str) -> Option<(&str, &str)> {
    let mut quote: Option<char> = None;
    for (i, c) in pair.char_indices() {
        match quote {
            Some(q) => {
                if c == q {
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
