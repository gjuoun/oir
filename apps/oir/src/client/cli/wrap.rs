//! Wraps one logical line to terminal display columns without dropping content.

/// Display width of one character: CJK/fullwidth characters take two columns.
pub(crate) fn char_width(c: char) -> usize {
    match u32::from(c) {
        0x1100..=0x115F
        | 0x2E80..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1FAFF
        | 0x20000..=0x3FFFD => 2,
        _ => 1,
    }
}

/// Hard-wraps styled cells into chunks of at most `columns` display columns;
/// the style tag travels with each character, and ANSI escapes are not part
/// of the cells so they never count toward the width. Nothing is dropped.
pub(crate) fn wrap_cells<T: Copy>(cells: &[(char, T)], columns: usize) -> Vec<Vec<(char, T)>> {
    if cells.is_empty() {
        return vec![Vec::new()];
    }
    if columns == usize::MAX {
        return vec![cells.to_vec()];
    }
    let mut lines: Vec<Vec<(char, T)>> = Vec::new();
    let mut cur: Vec<(char, T)> = Vec::new();
    let mut width = 0;
    for &(c, tag) in cells {
        let w = char_width(c);
        if width + w > columns && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
            width = 0;
        }
        cur.push((c, tag));
        width += w;
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}
