//! Wrap-aware visual layout for the raw-mode line editor: splits the
//! prompt block into the rows the terminal actually shows, counting
//! display width and hard wrap points (not just explicit newlines), so
//! cursor/row math stays right when one logical line wraps.
use std::io::Write;
use std::process::Stdio;

use super::interactive::columns_from;
use super::line_edit::LineEditor;
use super::wrap::char_width;

/// Prefix drawn before every buffer line after the first one.
const CONTINUATION: &str = "  ";

/// Visual rows of the rendered prompt block plus the cursor cell.
/// `cursor_row` may equal `rows.len()` (a phantom empty row) when the
/// cursor sits exactly past the last cell of a full row: the next
/// character typed would land there.
pub(super) struct Layout {
    pub(super) rows: Vec<String>,
    pub(super) cursor_row: usize,
    pub(super) cursor_col: usize,
}

fn place(rows: &mut Vec<String>, col: &mut usize, c: char, columns: usize) {
    let w = char_width(c);
    if *col > 0 && *col + w > columns {
        rows.push(String::new());
        *col = 0;
    }
    if let Some(last) = rows.last_mut() {
        last.push(c);
    }
    *col += w;
}

fn normalize(row: usize, col: usize, columns: usize) -> (usize, usize) {
    if col >= columns {
        (row + 1, col - columns)
    } else {
        (row, col)
    }
}

/// Builds the visual rows for `prompt` + `text` and locates the cursor
/// (a char index into `text`) in display cells. Wrapped rows carry no
/// prefix; logical lines after the first start with the continuation
/// prefix. Wide characters that do not fit move to the next row.
pub(super) fn layout(prompt: &str, text: &str, cursor: usize, columns: usize) -> Layout {
    let columns = columns.max(1);
    let mut rows = vec![String::new()];
    let mut col = 0usize;
    let mut pos = (0usize, 0usize);
    for c in prompt.chars() {
        place(&mut rows, &mut col, c, columns);
    }
    let mut count = 0usize;
    for (i, c) in text.chars().enumerate() {
        count = i + 1;
        if i == cursor {
            pos = normalize(rows.len() - 1, col, columns);
        }
        if c == '\n' {
            rows.push(CONTINUATION.to_owned());
            col = CONTINUATION.len();
        } else {
            place(&mut rows, &mut col, c, columns);
        }
    }
    if cursor >= count {
        pos = normalize(rows.len() - 1, col, columns);
    }
    Layout {
        rows,
        cursor_row: pos.0,
        cursor_col: pos.1,
    }
}

/// Text actually shown for the editor: hidden input (setup API key)
/// renders nothing, mirroring the cooked `stty -echo` behaviour.
pub(super) fn display_text(editor: &LineEditor, hidden: bool) -> (String, usize) {
    if hidden {
        (String::new(), 0)
    } else {
        (editor.text(), editor.cursor())
    }
}

/// Redraws the prompt block at the wrap-aware layout: moves up from
/// the previous cursor row, clears, writes every visual row, then
/// positions the cursor (stepping onto a phantom row when the cursor
/// sits exactly past the last cell of a full row).
pub(super) fn render(
    out: &mut impl Write,
    prompt: &str,
    editor: &LineEditor,
    last_row: &mut usize,
    columns: usize,
    hidden: bool,
) {
    if *last_row > 0 {
        let _ = write!(out, "\u{1b}[{}A", *last_row);
    }
    let (text, cursor) = display_text(editor, hidden);
    let lay = layout(prompt, &text, cursor, columns);
    let _ = write!(out, "\r\u{1b}[J");
    for (i, row) in lay.rows.iter().enumerate() {
        if i > 0 {
            let _ = write!(out, "\r\n");
        }
        let _ = out.write_all(row.as_bytes());
    }
    let bottom = lay.rows.len() - 1;
    if lay.cursor_row < bottom {
        let _ = write!(out, "\u{1b}[{}A", bottom - lay.cursor_row);
    } else if lay.cursor_row > bottom {
        let _ = write!(out, "\r\n");
    }
    let _ = write!(out, "\r");
    if lay.cursor_col > 0 {
        let _ = write!(out, "\u{1b}[{}C", lay.cursor_col);
    }
    let _ = out.flush();
    *last_row = lay.cursor_row;
}

/// Actual terminal width (`stty size` on stdin), falling back to the
/// COLUMNS-based default when that is unavailable (e.g. not a TTY).
pub(super) fn terminal_columns() -> usize {
    let sized = std::process::Command::new("stty")
        .arg("size")
        .stdin(Stdio::inherit())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.split_whitespace().nth(1).map(str::to_owned));
    if let Some(n) = sized
        .as_deref()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
    {
        return n;
    }
    columns_from(std::env::var("COLUMNS").ok().as_deref())
}

/// Moves from the cursor row to below the last visual row and writes
/// the newline that ends the prompt block (scrollback kept).
pub(super) fn move_below_block(
    out: &mut impl Write,
    prompt: &str,
    text: &str,
    cursor: usize,
    columns: usize,
    cursor_row: usize,
) {
    let bottom = layout(prompt, text, cursor, columns).rows.len() - 1;
    if cursor_row < bottom {
        let _ = write!(out, "\u{1b}[{}B", bottom - cursor_row);
    } else if cursor_row > bottom {
        let _ = write!(out, "\u{1b}[{}A", cursor_row - bottom);
    }
    let _ = write!(out, "\r\n");
}

#[cfg(test)]
mod tests {
    use super::layout;

    #[test]
    fn short_line_stays_on_prompt_row() {
        let l = layout("P: ", "abc", 3, 80);
        assert_eq!(l.rows, ["P: abc"]);
        assert_eq!((l.cursor_row, l.cursor_col), (0, 6));
    }

    #[test]
    fn long_line_wraps_without_prefix_and_cursor_follows() {
        let l = layout("P: ", "abcdefghij", 10, 10);
        assert_eq!(l.rows, ["P: abcdefg", "hij"]);
        assert_eq!((l.cursor_row, l.cursor_col), (1, 3));
    }

    #[test]
    fn cursor_exactly_at_wrap_boundary_is_phantom_row() {
        let l = layout("P: ", "abcdefg", 7, 10);
        assert_eq!(l.rows, ["P: abcdefg"]);
        assert_eq!((l.cursor_row, l.cursor_col), (1, 0));
        let l = layout("P: ", "abcdef", 6, 10);
        assert_eq!((l.cursor_row, l.cursor_col), (0, 9));
    }

    #[test]
    fn cursor_midline_at_boundary_starts_next_row() {
        let l = layout("P: ", "abcdefghij", 7, 10);
        assert_eq!((l.cursor_row, l.cursor_col), (1, 0));
        let l = layout("P: ", "abcdefghij", 6, 10);
        assert_eq!((l.cursor_row, l.cursor_col), (0, 9));
    }

    #[test]
    fn multiline_and_wrap_compose() {
        let l = layout("› ", "ab\ncdefgh", 9, 6);
        assert_eq!(l.rows, ["› ab", "  cdef", "gh"]);
        assert_eq!((l.cursor_row, l.cursor_col), (2, 2));
        let l = layout("› ", "ab\ncdefgh", 2, 6);
        assert_eq!((l.cursor_row, l.cursor_col), (0, 4));
    }

    #[test]
    fn wide_char_at_boundary_moves_to_next_row() {
        let l = layout("", "abcd漢x", 6, 5);
        assert_eq!(l.rows, ["abcd", "漢x"]);
        assert_eq!((l.cursor_row, l.cursor_col), (1, 3));
    }

    #[test]
    fn prompt_wider_than_columns_wraps_too() {
        let l = layout("12345", "ab", 2, 3);
        assert_eq!(l.rows, ["123", "45a", "b"]);
        assert_eq!((l.cursor_row, l.cursor_col), (2, 1));
    }
}
