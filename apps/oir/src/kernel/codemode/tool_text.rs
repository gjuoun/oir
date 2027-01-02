//! JS-faithful lookup formatting for tool specifications: short descriptions,
//! `api.get` signature lookup and `api.search` prefix/keyword matching.

use super::tool_spec::ToolEntry;

pub(super) fn api_get_impl(entries: &[ToolEntry], names: &[String]) -> String {
    if names.is_empty() {
        return "api.get(name): pass one or more tool names".to_owned();
    }
    names
        .iter()
        .map(|name| {
            entries
                .iter()
                .find(|t| &t.name == name)
                .map_or_else(|| unknown_lookup(entries, name), signature_of)
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn unknown_lookup(entries: &[ToolEntry], name: &str) -> String {
    let near = nearest(entries, name);
    if near.is_empty() {
        format!("unknown tool: {name}")
    } else {
        format!("unknown tool: {name} (closest: {})", near.join(", "))
    }
}

fn signature_of(tool: &ToolEntry) -> String {
    if tool.signature.is_empty() {
        format!(
            "/** {} */\n{}: (args: object) => Promise<string>;",
            short_description(&tool.description),
            tool.name
        )
    } else {
        tool.signature.clone()
    }
}

pub(super) fn api_search_impl(entries: &[ToolEntry], query: &str) -> String {
    let q = String::from_utf16(trim_ws(&u16s(query))).unwrap_or_default();
    if q.is_empty() {
        return "api.search(prefixOrQuery): pass a tool-name prefix (e.g. \"mcp__server\") or keyword query"
            .to_owned();
    }
    if q.starts_with("mcp__") {
        let prefix = if q.ends_with("__") {
            q.clone()
        } else {
            format!("{q}__")
        };
        let matches: Vec<&ToolEntry> = entries
            .iter()
            .filter(|t| t.name == q || t.name.starts_with(&prefix))
            .collect();
        return format_matches(&q, &matches);
    }
    let lower_q = q.to_lowercase();
    let terms = split_ws(&u16s(&lower_q));
    let mut scored: Vec<(i64, usize, &ToolEntry)> = Vec::new();
    for (idx, tool) in entries.iter().enumerate() {
        let name = tool.name.to_lowercase();
        let desc = tool.description.to_lowercase();
        let mut score: i64 = 0;
        for term in &terms {
            if name == *term {
                score += 8;
            } else if name.contains(term.as_str()) {
                score += 4;
            }
            if desc.contains(term.as_str()) {
                score += 1;
            }
        }
        if score > 0 {
            scored.push((score, idx, tool));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let matches: Vec<&ToolEntry> = scored.into_iter().map(|(_, _, t)| t).collect();
    format_matches(&q, &matches)
}

fn format_matches(q: &str, matches: &[&ToolEntry]) -> String {
    if matches.is_empty() {
        return format!("no tools match: {q}");
    }
    matches
        .iter()
        .map(|t| format!("{} — {}", t.name, short_description(&t.description)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn u16s(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn is_js_ws(u: u16) -> bool {
    matches!(
        u,
        0x0009..=0x000D
            | 0x0020
            | 0x00A0
            | 0x1680
            | 0x2000..=0x200A
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
            | 0xFEFF
    )
}

fn trim_ws(mut units: &[u16]) -> &[u16] {
    while let Some((first, rest)) = units.split_first() {
        if is_js_ws(*first) {
            units = rest;
        } else {
            break;
        }
    }
    trim_end_ws(units)
}

fn trim_end_ws(mut units: &[u16]) -> &[u16] {
    while let Some((last, rest)) = units.split_last() {
        if is_js_ws(*last) {
            units = rest;
        } else {
            break;
        }
    }
    units
}

fn collapse_ws(units: &[u16]) -> Vec<u16> {
    let mut out = Vec::with_capacity(units.len());
    for &u in units {
        if is_js_ws(u) {
            if out.last().copied() != Some(0x20) {
                out.push(0x20);
            }
        } else {
            out.push(u);
        }
    }
    out
}

fn split_ws(units: &[u16]) -> Vec<String> {
    let mut terms = Vec::new();
    let mut cur: Vec<u16> = Vec::new();
    for &u in units {
        if is_js_ws(u) {
            if !cur.is_empty() {
                terms.push(String::from_utf16(&cur).unwrap_or_default());
                cur.clear();
            }
        } else {
            cur.push(u);
        }
    }
    if !cur.is_empty() {
        terms.push(String::from_utf16(&cur).unwrap_or_default());
    }
    terms
}

/// Short description (first sentence / clause) shared with the prompt rules.
pub(crate) fn short_description(description: &str) -> String {
    let cleaned = collapse_ws(&u16s(description));
    let text = trim_ws(&cleaned);
    if text.is_empty() {
        return String::new();
    }
    let mut cut = text.len();
    for (i, &c) in text.iter().enumerate() {
        if c == 0x2E && (i + 1 == text.len() || is_js_ws(text[i + 1])) {
            cut = i;
            break;
        }
        if c == 0x3A && text.get(i + 1).is_some_and(|&u| is_js_ws(u)) {
            cut = i;
            break;
        }
        if c == 0x3B && i > 0 && text[i - 1] == 0x29 {
            cut = i;
            break;
        }
    }
    let mut s = trim_ws(&text[..cut]);
    if s.last().copied() == Some(0x29)
        && let Some(pos) = s.windows(2).rposition(|w| w[0] == 0x20 && w[1] == 0x28)
    {
        s = trim_end_ws(&s[..pos]);
    }
    let mut out = s.to_vec();
    if !matches!(out.last(), Some(0x2E | 0x21 | 0x3F)) {
        out.push(0x2E);
    }
    String::from_utf16(&out).unwrap_or_default()
}

fn edit_distance(a: &[u16], b: &[u16]) -> i64 {
    let b_len = i64::try_from(b.len()).unwrap_or(i64::MAX);
    let mut row: Vec<i64> = (0..=b_len).collect();
    for (pos, a_cell) in a.iter().enumerate() {
        let i = i64::try_from(pos).unwrap_or(i64::MAX) + 1;
        let mut prev = row[0];
        row[0] = i;
        for (j, b_cell) in b.iter().enumerate() {
            let idx = j + 1;
            let tmp = row[idx];
            let cost = i64::from(a_cell != b_cell);
            row[idx] = (row[idx] + 1).min(row[j] + 1).min(prev + cost);
            prev = tmp;
        }
    }
    row[b.len()]
}

fn nearest(entries: &[ToolEntry], name: &str) -> Vec<String> {
    let n = name.to_lowercase();
    let n_units = u16s(&n);
    let mut scored: Vec<(i64, Vec<u16>, usize, String)> = entries
        .iter()
        .enumerate()
        .map(|(idx, t)| {
            let lower = t.name.to_lowercase();
            let lower_units = u16s(&lower);
            let mut score = -edit_distance(&n_units, &lower_units) * 10;
            if lower.starts_with(&n) || n.starts_with(&lower) {
                score += 5;
            }
            if lower.contains(&n) {
                score += 2;
            }
            (score, u16s(&t.name), idx, t.name.clone())
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    scored
        .into_iter()
        .take(3)
        .map(|(_, _, _, name)| name)
        .collect()
}
