use super::{MAX_OUTPUT, ToolCtx, ToolOutput};

/// How one tool's oversized output is handled: the cap on bytes returned
/// whole, the head/tail preview sizes once spilled, and the instruction that
/// tells the model how to read the rest of the spilled file.
pub(crate) struct OutputPolicy {
    /// Max bytes returned whole; `None` means never capped (write/edit only
    /// acknowledge a change, so their result is tiny by construction).
    pub cap: Option<usize>,
    /// Head bytes of the preview shown when the result is spilled.
    pub head: usize,
    /// Tail bytes of the preview shown when the result is spilled.
    pub tail: usize,
    /// How to read the rest of the spilled file.
    pub hint: &'static str,
}

const FILE_HINT: &str =
    "page through it with read (start_line/end_line) or search it with bash (grep)";
const SHELL_HINT: &str =
    "search it with bash (grep, sed -n) or re-run the command with narrower output";

const SHELL_POLICY: OutputPolicy = OutputPolicy {
    cap: Some(MAX_OUTPUT),
    head: 1 << 10,
    tail: 2 << 10,
    hint: SHELL_HINT,
};

const FILE_POLICY: OutputPolicy = OutputPolicy {
    cap: Some(MAX_OUTPUT),
    head: 2 << 10,
    tail: 1 << 10,
    hint: FILE_HINT,
};

const MCP_POLICY: OutputPolicy = OutputPolicy {
    cap: Some(MAX_OUTPUT),
    head: 2 << 10,
    tail: 1 << 10,
    hint: FILE_HINT,
};

const UNBOUNDED: OutputPolicy = OutputPolicy {
    cap: None,
    head: 0,
    tail: 0,
    hint: "",
};

/// Per-tool output policy. Shell results keep more of the tail (errors and
/// summaries live at the end); file-shaped results keep more of the head.
/// write/edit are never capped; MCP results (and anything else) use the file
/// policy.
pub(crate) fn policy_for(tool: &str) -> OutputPolicy {
    match tool {
        "bash" | "job_list" | "job_status" | "job_kill" => SHELL_POLICY,
        "write" | "edit" => UNBOUNDED,
        "codemode" => FILE_POLICY,
        t if t.starts_with("mcp__") => MCP_POLICY,
        _ => FILE_POLICY,
    }
}

/// Retention preview policy: every family (write/edit included) gets a
/// bounded head/tail preview when projected to the model.
pub(crate) fn retain_policy(tool: &str) -> OutputPolicy {
    match tool {
        "bash" | "job_list" | "job_status" | "job_kill" => SHELL_POLICY,
        _ => FILE_POLICY,
    }
}

/// The exact spill-note wording shared by the tool layer and the model
/// projection; without a path the reference is omitted.
pub(crate) fn spill_note(
    content_len: usize,
    total_lines: usize,
    path: Option<&std::path::Path>,
    hint: &str,
) -> String {
    match path {
        Some(path) => format!(
            "[oir] The output above is {content_len} bytes ({total_lines} lines), too long to show whole: only
    its beginning and end are shown. The full output is saved at {}; {hint}.",
            path.display()
        ),
        None => format!(
            "[oir] The output above is {content_len} bytes ({total_lines} lines), too long to show whole: only
    its beginning and end are shown; {hint}."
        ),
    }
}

/// Filename-safe tool name for spill/retention paths.
pub(crate) fn sanitize_tool_name(tool: &str) -> String {
    tool.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Applies the tool's [`OutputPolicy`]: saves oversized output whole and
/// replaces it with a bounded preview plus a note pointing at the saved file.
/// If saving fails, falls back to bounded text with an elision marker.
pub(crate) fn spill_if_needed(tool: &str, out: ToolOutput, ctx: &ToolCtx) -> ToolOutput {
    let policy = policy_for(tool);
    let Some(cap) = policy.cap else {
        return out;
    };
    let ToolOutput {
        content,
        is_error,
        change,
        images,
    } = out;
    if content.len() <= cap {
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
            content: truncate_middle(&content, cap),
            is_error,
            change,
            images,
        };
    }
    let (preview, total_lines) = preview(&content, policy.head, policy.tail);
    let note = spill_note(content.len(), total_lines, Some(&path), policy.hint);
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
    let safe = sanitize_tool_name(tool);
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

pub(crate) fn preview(s: &str, head_max: usize, tail_max: usize) -> (String, usize) {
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

/// Keeps the first two-thirds and last third of an oversized string,
/// reserving 64 bytes for the `[... N bytes elided ...]` marker so the
/// result never exceeds `max`.
pub(crate) fn truncate_middle(s: &str, max: usize) -> String {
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
