pub(super) struct Doc {
    pub(super) fields: Vec<(String, String)>,
    pub(super) body: String,
}

pub(super) fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

/// Parse frontmatter/body split of oi frontmatter.parse: a leading ---
/// fence closed by a --- line; flat key: value keys, >/|
/// block scalars joined from indented continuations, quoted values
/// unquoted. Nested (indented) lines are not modelled.
/// Err(()) means an unterminated fence.
pub(super) fn parse_document(text: &str) -> Result<Doc, ()> {
    let t = text.trim_start_matches([' ', '\t', '\r', '\n', '\u{feff}']);
    if !t.starts_with("---") {
        return Ok(Doc {
            fields: Vec::new(),
            body: trim(text).to_owned(),
        });
    }
    let rest = &t[3..];
    let nl0 = rest.find('\n').ok_or(())?;
    let rest = &rest[nl0 + 1..];
    let mut front_end: Option<usize> = None;
    let mut pos = 0;
    while pos <= rest.len() {
        let nl = rest[pos..].find('\n').map_or(rest.len(), |i| pos + i);
        if rest[pos..nl].trim_end_matches([' ', '\t', '\r']) == "---" {
            front_end = Some(pos);
            break;
        }
        if nl >= rest.len() {
            break;
        }
        pos = nl + 1;
    }
    let front_end = front_end.ok_or(())?;
    let front = &rest[..front_end];
    let body = match rest[front_end..].find('\n') {
        Some(i) => &rest[front_end + i + 1..],
        None => "",
    };

    let lines: Vec<&str> = front.lines().collect();
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        let trimmed = trim(line);
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        let Some(colon) = line.find(':') else {
            continue;
        };
        let key = trim(&line[..colon]).to_owned();
        let mut val = trim(&line[colon + 1..]).to_owned();
        if val.starts_with('>') || val.starts_with('|') {
            let folded = val.starts_with('>');
            let mut joined = String::new();
            while i < lines.len() {
                let next = lines[i];
                if !next.is_empty() && !next.starts_with(' ') && !next.starts_with('\t') {
                    break;
                }
                i += 1;
                let piece = trim(next);
                if !joined.is_empty() {
                    joined.push(if folded { ' ' } else { '\n' });
                }
                joined.push_str(piece);
            }
            val = joined;
        } else {
            val = unquote(&val).to_owned();
        }
        fields.push((key, val));
    }
    Ok(Doc {
        fields,
        body: trim(body).to_owned(),
    })
}

fn unquote(v: &str) -> &str {
    if v.len() >= 2
        && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\'')))
    {
        &v[1..v.len() - 1]
    } else {
        v
    }
}
