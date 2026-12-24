use std::path::PathBuf;

pub const MAX_SKILL_BYTES: usize = 1 << 20;

/// One discovered skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub dir: PathBuf,
    pub path: PathBuf,
}

/// A skipped entry (missing/invalid/unreadable/outside-project), for doctor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillIssue {
    pub path: PathBuf,
    pub detail: String,
}

/// Loaded skill registry (kernel-open snapshot).
#[derive(Debug, Default)]
pub struct Skills {
    pub list: Vec<Skill>,
    pub issues: Vec<SkillIssue>,
    pub excluded: Vec<String>,
}

pub(super) fn valid_name(n: &str) -> bool {
    if n.is_empty() || n.len() > 64 {
        return false;
    }
    if !n
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' || c == ':')
    {
        return false;
    }
    !n.starts_with(':') && !n.ends_with(':')
}

pub(super) fn is_reserved(name: &str) -> bool {
    matches!(name, "compact" | "skills")
}

pub fn first_line(s: &str, max: usize) -> String {
    let line = s.split('\n').next().unwrap_or("");
    if line.len() <= max {
        return line.to_owned();
    }
    let mut cut = max;
    while cut > 0 && !line.is_char_boundary(cut) {
        cut -= 1;
    }
    line[..cut].to_owned()
}

pub(super) fn trim_space(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

fn unquote(v: &str) -> &str {
    let b = v.as_bytes();
    if b.len() >= 2
        && ((b[0] == b'"' && b[b.len() - 1] == b'"') || (b[0] == b'\'' && b[b.len() - 1] == b'\''))
    {
        &v[1..v.len() - 1]
    } else {
        v
    }
}

#[derive(Debug, Default)]
pub struct Frontmatter {
    pub fields: Vec<(String, String)>,
    pub body: String,
}

impl Frontmatter {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// Parse the oi YAML-subset frontmatter; Err detail on unterminated block.
pub fn parse_frontmatter(text: &str) -> Result<Frontmatter, String> {
    let t = text.trim_start_matches([' ', '\t', '\r', '\n', '\u{feff}']);
    if !t.starts_with("---") {
        return Ok(Frontmatter {
            fields: Vec::new(),
            body: trim_space(text).to_owned(),
        });
    }
    let rest = &t[3..];
    let Some(nl0) = rest.find('\n') else {
        return Err("unterminated frontmatter".to_owned());
    };
    let rest = &rest[nl0 + 1..];
    let mut front_end: Option<usize> = None;
    let mut pos = 0usize;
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
    let Some(front_end) = front_end else {
        return Err("unterminated frontmatter".to_owned());
    };
    let front = &rest[..front_end];
    let body = match rest[front_end..].find('\n') {
        Some(i) => &rest[front_end + i + 1..],
        None => "",
    };
    let lines: Vec<&str> = front
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = trim_space(line);
        if trimmed.is_empty() || trimmed.starts_with('#') {
            i += 1;
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            i += 1;
            continue;
        }
        let Some(colon) = line.find(':') else {
            i += 1;
            continue;
        };
        let key = trim_space(&line[..colon]).to_owned();
        let val_raw = trim_space(&line[colon + 1..]);
        let value = if val_raw.starts_with('>') || val_raw.starts_with('|') {
            let folded = val_raw.starts_with('>');
            let mut out = String::new();
            while i + 1 < lines.len() {
                let next = lines[i + 1];
                if !next.is_empty() && !next.starts_with(' ') && !next.starts_with('\t') {
                    break;
                }
                i += 1;
                let piece = trim_space(next);
                if !out.is_empty() {
                    out.push(if folded { ' ' } else { '\n' });
                }
                out.push_str(piece);
            }
            out
        } else {
            unquote(val_raw).to_owned()
        };
        fields.push((key, value));
        i += 1;
    }
    Ok(Frontmatter {
        fields,
        body: trim_space(body).to_owned(),
    })
}
