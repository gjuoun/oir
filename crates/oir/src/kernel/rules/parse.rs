use super::types::{Effect, ParseError, Rule};

/// 解析 `tool` 或 `tool(spec)` 形式的规则。
pub fn parse(effect: Effect, text: &str) -> Result<Rule, ParseError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(ParseError::Empty);
    }
    let Some(open) = text.find('(') else {
        if !valid_tool(text) {
            return Err(ParseError::InvalidTool);
        }
        return Ok(Rule {
            effect,
            text: text.to_string(),
            tool: text.to_string(),
            spec: None,
            trusted: true,
        });
    };
    if !text.ends_with(')') {
        return Err(ParseError::Unterminated);
    }
    let tool = &text[..open];
    if !valid_tool(tool) {
        return Err(ParseError::InvalidTool);
    }
    let spec = text[open + 1..text.len() - 1].trim();
    Ok(Rule {
        effect,
        text: text.to_string(),
        tool: tool.to_string(),
        spec: (!spec.is_empty()).then(|| spec.to_string()),
        trusted: true,
    })
}

fn valid_tool(tool: &str) -> bool {
    !tool.is_empty()
        && tool
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'*')
}

/// `*` 匹配任意字符（包括空格和斜杠）；"X *" 也匹配 "X" 本身。
/// 旧语法 "X:*" 等价于 "X *"。
pub fn command_matches(spec_in: &str, cmd_in: &str) -> bool {
    let cmd = cmd_in.trim();
    let spec_in = spec_in.trim();
    let mut spec = spec_in;
    if let Some(stripped) = spec.strip_suffix(":*") {
        spec = stripped;
    }
    if let Some(stripped) = spec.strip_suffix(" *") {
        let prefix = stripped.trim();
        if cmd == prefix {
            return true;
        }
        if spec_in.ends_with(":*") {
            return cmd == prefix
                || cmd
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with(' '));
        }
    } else if spec_in.ends_with(":*") {
        return cmd == spec
            || cmd
                .strip_prefix(spec)
                .is_some_and(|rest| rest.starts_with(' '));
    }
    wildcard(spec, cmd)
}

/// `*` 匹配任意字符（含空格与斜杠）；迭代实现，O(1) 栈深。
pub(super) fn wildcard(p: &str, s: &str) -> bool {
    let p = p.as_bytes();
    let s = s.as_bytes();
    let mut pi = 0usize;
    let mut si = 0usize;
    let mut backtrack_pat: Option<usize> = None;
    let mut retry_txt = 0usize;
    while si < s.len() {
        if pi < p.len() && p[pi] == b'*' {
            while pi < p.len() && p[pi] == b'*' {
                pi += 1;
            }
            backtrack_pat = Some(pi);
            retry_txt = si;
        } else if pi < p.len() && p[pi] == s[si] {
            pi += 1;
            si += 1;
        } else if let Some(sp) = backtrack_pat {
            retry_txt += 1;
            si = retry_txt;
            pi = sp;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

/// 命令是否含命令替换：`$(...)`、反引号、`<(...)`、`>(...)`（单引号内不算）。
pub fn has_substitution(cmd: &str) -> bool {
    let bytes = cmd.as_bytes();
    let mut quote = 0u8;
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i];
        if quote == b'\'' {
            if c == b'\'' {
                quote = 0;
            }
            i += 1;
            continue;
        }
        if c == b'\\' {
            i += 2;
            continue;
        }
        if c == b'\'' && quote == 0 {
            quote = b'\'';
        } else if c == b'"' {
            quote = if quote == b'"' { 0 } else { b'"' };
        }
        if c == b'`' {
            return true;
        }
        if c == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'(' {
            return true;
        }
        if (c == b'<' || c == b'>') && i + 1 < bytes.len() && bytes[i + 1] == b'(' && quote == 0 {
            return true;
        }
        i += 1;
    }
    false
}

/// 把命令行拆成简单命令：按引号外的 `&&` `||` `;` `|` `&` 与换行切分。
pub fn split_command(cmd: &str) -> Vec<&str> {
    let bytes = cmd.as_bytes();
    let mut out = Vec::new();
    let mut quote = 0u8;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i];
        if quote == b'\'' {
            if c == b'\'' {
                quote = 0;
            }
            i += 1;
            continue;
        }
        if c == b'\\' {
            i += 2;
            continue;
        }
        if c == b'"' {
            quote = if quote == b'"' { 0 } else { b'"' };
            i += 1;
            continue;
        }
        if quote == b'"' {
            i += 1;
            continue;
        }
        if c == b'\'' {
            quote = b'\'';
            i += 1;
            continue;
        }
        let sep = if (c == b'&' || c == b'|') && i + 1 < bytes.len() && bytes[i + 1] == c {
            2
        } else {
            usize::from(c == b';' || c == b'|' || c == b'&' || c == b'\n')
        };
        if sep == 0 {
            i += 1;
            continue;
        }
        // `2>&1` 与 `&>` 是重定向，不是分隔符
        if c == b'&'
            && sep == 1
            && ((i > 0 && bytes[i - 1] == b'>') || (i + 1 < bytes.len() && bytes[i + 1] == b'>'))
        {
            i += 1;
            continue;
        }
        let part = cmd[start..i].trim();
        if !part.is_empty() {
            out.push(part);
        }
        i += sep;
        start = i;
    }
    let last = cmd[start..].trim();
    if !last.is_empty() {
        out.push(last);
    }
    out
}

/// 简单命令是否用 `>` / `>>` 写文件（引号外）。
/// `2>&1`、`>&2` 与 `>/dev/null` 不算。
pub fn has_file_redirect(part: &str) -> bool {
    let bytes = part.as_bytes();
    let mut quote = 0u8;
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i];
        if quote != 0 {
            if c == quote {
                quote = 0;
            } else if c == b'\\' && quote == b'"' {
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if c == b'\\' {
            i += 2;
            continue;
        }
        if c == b'\'' || c == b'"' {
            quote = c;
            i += 1;
            continue;
        }
        if c != b'>' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        if j < bytes.len() && (bytes[j] == b'>' || bytes[j] == b'|') {
            j += 1;
        }
        while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b'&' {
            i = j + 1;
            continue;
        }
        if bytes[j..].starts_with(b"/dev/null") {
            i = j + 1;
            continue;
        }
        return true;
    }
    false
}
