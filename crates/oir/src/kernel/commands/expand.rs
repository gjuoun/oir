use super::parse::trim;
use super::registry::CommandSet;

/// Name rules copied from oi validName: 1..=64 bytes of [a-z0-9_-]
/// plus ':' as the subfolder separator, never leading or trailing ':'.
pub fn valid_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 {
        return false;
    }
    if !name
        .bytes()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-' | b':'))
    {
        return false;
    }
    !name.starts_with(':') && !name.ends_with(':')
}

/// Splits /name rest (leading slash optional) into name and arguments.
pub fn split(text: &str) -> (&str, &str) {
    let mut t = trim(text);
    if t.starts_with('/') {
        t = &t[1..];
    }
    let end = t.find([' ', '\t', '\r', '\n']).unwrap_or(t.len());
    let args = trim(&t[end..]);
    (&t[..end], args)
}

/// Shell-like words: whitespace separates, double or single quotes group.
pub fn split_words(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let q = bytes[i];
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end] != q {
                end += 1;
            }
            out.push(&s[start..end]);
            i = (end + 1).min(bytes.len());
            continue;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        out.push(&s[start..i]);
    }
    out
}

/// The template with $ARGUMENTS and $1..$9 filled in.
pub fn render(template: &str, args: &str) -> String {
    let words = split_words(args);
    let bytes = template.as_bytes();
    let mut out = String::new();
    let mut used = false;
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$' {
            if template[i..].starts_with("$ARGUMENTS") {
                out.push_str(&template[start..i]);
                out.push_str(args);
                i += "$ARGUMENTS".len();
                start = i;
                used = true;
                continue;
            }
            if i + 1 < bytes.len() && (b'1'..=b'9').contains(&bytes[i + 1]) {
                let n = usize::from(bytes[i + 1] - b'1');
                out.push_str(&template[start..i]);
                if n < words.len() {
                    out.push_str(words[n]);
                }
                i += 2;
                start = i;
                used = true;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&template[start..]);
    if !used && !args.is_empty() {
        out.push_str("\n\n");
        out.push_str(args);
    }
    out
}

/// Result of expanding a leading /<name> against a CommandSet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expanded {
    /// The user message text the model sees.
    pub text: String,
    /// The command as typed ("/review src").
    pub command: String,
    /// The command's model ("" = the session's model).
    pub model: String,
}

/// Expand text when its trimmed form starts with '/' whose next
/// character is neither '/' nor a space (oi guard, so //x and / x
/// stay literal) and a name in set matches exactly. Otherwise None.
pub fn expand(set: &CommandSet, text: &str) -> Option<Expanded> {
    let trimmed = trim(text);
    let b = trimmed.as_bytes();
    if b.len() <= 1 || b[0] != b'/' || b[1] == b'/' || b[1] == b' ' {
        return None;
    }
    let (name, args) = split(trimmed);
    let cmd = set.find(name)?;
    Some(Expanded {
        text: render(&cmd.template, args),
        command: trimmed.to_owned(),
        model: cmd.model.clone(),
    })
}

pub(super) fn first_line(s: &str, max: usize) -> String {
    let line = s.lines().next().unwrap_or("");
    if line.len() <= max {
        return line.to_owned();
    }
    let mut cut = max;
    while cut > 0 && !line.is_char_boundary(cut) {
        cut -= 1;
    }
    line[..cut].to_owned()
}
