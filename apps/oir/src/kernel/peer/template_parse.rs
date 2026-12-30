//! Frontmatter value parsing helpers for peer templates (split from
//! template.rs for the 300-line gate).

use std::collections::BTreeMap;

/// Unquote one scalar value: double-quoted (with backslash escapes),
/// single-quoted, or bare. A value that starts with a quote must be
/// properly closed; quotes inside a bare value are rejected.
pub(super) fn unquote(value: &str) -> Result<String, String> {
    let v = value.trim();
    if let Some(inner) = v.strip_prefix('"') {
        let Some(inner) = inner.strip_suffix('"') else {
            return Err(format!("unclosed quote in value {v:?}"));
        };
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some(next) => out.push(next),
                    None => return Err(format!("dangling backslash in value {v:?}")),
                }
            } else if c == '"' {
                return Err(format!("unescaped quote in value {v:?}"));
            } else {
                out.push(c);
            }
        }
        Ok(out)
    } else if let Some(inner) = v.strip_prefix('\'') {
        let Some(inner) = inner.strip_suffix('\'') else {
            return Err(format!("unclosed quote in value {v:?}"));
        };
        if inner.contains('\'') {
            return Err(format!("unescaped quote in value {v:?}"));
        }
        Ok(inner.to_owned())
    } else if v.contains('"') || v.contains('\'') {
        Err(format!("malformed quoted value {v:?}"))
    } else {
        Ok(v.to_owned())
    }
}

/// Split on commas outside quotes; backslash escapes inside double
/// quotes do not close the quote. A trailing comma is allowed; empty
/// items in the middle are returned as empty strings so the caller can
/// reject them. Unclosed quotes, text glued after a closing quote and
/// unquoted flow brackets are errors. In map mode (env), the first
/// unquoted colon of an entry may follow a quoted key.
fn split_top_level(inner: &str, is_map: bool) -> Result<Vec<String>, String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut after_quote = false;
    let mut seen_colon = false;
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
                    after_quote = true;
                }
            }
            None if after_quote => {
                if c == ',' {
                    after_quote = false;
                    seen_colon = false;
                    parts.push(std::mem::take(&mut cur));
                } else if is_map && !seen_colon && c == ':' {
                    seen_colon = true;
                    after_quote = false;
                    cur.push(c);
                } else if !c.is_whitespace() {
                    return Err(format!("missing comma near {c:?} in {inner:?}"));
                }
            }
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                cur.push(c);
            }
            None if c == ',' => {
                seen_colon = false;
                parts.push(std::mem::take(&mut cur));
            }
            None if c == ':' => {
                seen_colon = true;
                cur.push(c);
            }
            None if matches!(c, '[' | ']' | '{' | '}') => {
                return Err(format!(
                    "unexpected {c:?} in a flow value (quote values that contain brackets) in {inner:?}"
                ));
            }
            None => cur.push(c),
        }
    }
    if quote.is_some() {
        return Err(format!("unclosed quote in {inner:?}"));
    }
    if !cur.trim().is_empty() {
        parts.push(cur);
    }
    Ok(parts)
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
    for item in split_top_level(inner, false).map_err(|e| format!("peer template {name:?}: {e}"))? {
        if item.trim().is_empty() {
            return Err(format!(
                "peer template {name:?}: command has an empty element"
            ));
        }
        argv.push(unquote(&item).map_err(|e| format!("peer template {name:?}: command {e}"))?);
    }
    if argv.is_empty() {
        return Err(format!("peer template {name:?}: command must not be empty"));
    }
    if argv[0].trim().is_empty() {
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
    for pair in split_top_level(inner, true).map_err(|e| format!("peer template {name:?}: {e}"))? {
        if pair.trim().is_empty() {
            return Err(format!("peer template {name:?}: env has an empty element"));
        }
        let Some((key, value)) = split_key_value(&pair) else {
            return Err(format!(
                "peer template {name:?}: env entry {pair:?} is not KEY: VALUE"
            ));
        };
        let key = unquote(key).map_err(|e| format!("peer template {name:?}: env key {e}"))?;
        if key.trim().is_empty() {
            return Err(format!(
                "peer template {name:?}: env entry {pair:?} has an empty key"
            ));
        }
        let value = unquote(value).map_err(|e| format!("peer template {name:?}: env value {e}"))?;
        if value.trim().is_empty() {
            return Err(format!(
                "peer template {name:?}: env key {key:?} has an empty value"
            ));
        }
        if env.insert(key.clone(), value).is_some() {
            return Err(format!("peer template {name:?}: env repeats key {key:?}"));
        }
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
