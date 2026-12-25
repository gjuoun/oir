use super::{MAX_OUTPUT, ToolCtx, ToolOutput};

const SHELL_PREVIEW: (usize, usize) = (4 << 10, 12 << 10);

const DEFAULT_PREVIEW: (usize, usize) = (12 << 10, 4 << 10);

/// Saves oversized output whole and replaces it with a bounded preview plus a
/// note pointing at the saved file. If saving fails, falls back to bounded
/// text with an elision marker.
pub(super) fn spill_if_needed(tool: &str, out: ToolOutput, ctx: &ToolCtx) -> ToolOutput {
    let ToolOutput {
        content,
        is_error,
        change,
        images,
    } = out;
    if content.len() <= MAX_OUTPUT {
        return ToolOutput {
            content,
            is_error,
            change,
            images,
        };
    }
    let dir = if let (Some(data_dir), Some(session)) = (&ctx.data_dir, &ctx.session) {
        data_dir.join("tool-output").join(session)
    } else {
        std::env::temp_dir().join("oir").join("tool-output")
    };
    let path = dir.join(spill_file_name(tool));
    if std::fs::create_dir_all(&dir).is_err() || std::fs::write(&path, content.as_bytes()).is_err()
    {
        return ToolOutput {
            content: truncate_middle(&content, MAX_OUTPUT),
            is_error,
            change,
            images,
        };
    }
    let (head_max, tail_max) = if tool == "bash" {
        SHELL_PREVIEW
    } else {
        DEFAULT_PREVIEW
    };
    let (preview, total_lines) = preview(&content, head_max, tail_max);
    let note = format!(
        "[oir] The output above is {} bytes ({total_lines} lines), too long to show whole: only its beginning and end are shown. The full output is saved at {}; page through it with read (start_line/end_line) or search it with bash.",
        content.len(),
        path.display()
    );
    ToolOutput {
        content: format!("{preview}\n{note}"),
        is_error,
        change,
        images,
    }
}

fn spill_file_name(tool: &str) -> String {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let safe: String = tool
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{safe}-{}-{nanos}-{seq}.txt", std::process::id())
}

fn line_count(s: &str) -> usize {
    s.bytes().filter(|&b| b == b'\n').count() + usize::from(!s.is_empty() && !s.ends_with('\n'))
}

fn cut_utf8_len(s: &str, max: usize) -> usize {
    if s.len() <= max {
        return s.len();
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    end
}

fn preview(s: &str, head_max: usize, tail_max: usize) -> (String, usize) {
    debug_assert!(s.len() > head_max + tail_max);
    let mut h = cut_utf8_len(s, head_max);
    if let Some(nl) = s[..h].rfind('\n')
        && nl > 0
    {
        h = nl + 1;
    }
    let mut t = s.len().saturating_sub(tail_max);
    while t < s.len() && !s.is_char_boundary(t) {
        t += 1;
    }
    if let Some(rel) = s[t..].find('\n')
        && t + rel + 1 < s.len()
    {
        t += rel + 1;
    }
    let head = &s[..h];
    let tail = &s[t..];
    let omitted = &s[h..t];
    let total = line_count(s);
    let shown = head.bytes().filter(|&b| b == b'\n').count() + line_count(tail);
    let newline = if !head.is_empty() && !head.ends_with('\n') {
        "\n"
    } else {
        ""
    };
    let text = format!(
        "{head}{newline}[… {} lines ({} bytes) not shown …]\n{tail}",
        total.saturating_sub(shown),
        omitted.len()
    );
    (text, total)
}

fn truncate_middle(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let budget = max.saturating_sub(64);
    let head_budget = budget * 2 / 3;
    let h = cut_utf8_len(s, head_budget);
    let tail_budget = budget - head_budget;
    let mut t = s.len().saturating_sub(tail_budget);
    while t < s.len() && !s.is_char_boundary(t) {
        t += 1;
    }
    format!(
        "{}\n\n[... {} bytes elided ...]\n\n{}",
        &s[..h],
        t.saturating_sub(h),
        &s[t..]
    )
}
