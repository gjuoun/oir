//! Wraps one logical line to terminal columns without dropping content.
//! Continuation lines carry a two-space indent (counted in the width).

/// Hard-wraps a line into chunks of at most columns characters; every
/// chunk after the first is prefixed with two spaces. Nothing is dropped:
/// joining the chunks (minus continuation indents) restores the line.
pub(crate) fn wrap_to_columns(line: &str, columns: usize) -> Vec<String> {
    if columns == 0 || line.is_empty() {
        return vec![line.to_owned()];
    }
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    let mut width = columns;
    loop {
        let end = (start + width).min(chars.len());
        let chunk: String = chars[start..end].iter().collect();
        out.push(if out.is_empty() {
            chunk
        } else {
            format!("  {chunk}")
        });
        if end >= chars.len() {
            break;
        }
        start = end;
        width = columns.saturating_sub(2).max(1);
    }
    out
}
