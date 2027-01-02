use super::*;
use crate::kernel::retain::{self, RetainCtx};
use crate::kernel::wire::json::sval_opt;

/// Rough token count for a byte length (oi tokensOf: bytes / 4).
pub fn tokens_of_bytes(n: usize) -> i64 {
    i64::try_from(n / 4).unwrap_or(i64::MAX)
}

pub fn event_tokens(ev: &Event) -> i64 {
    event_tokens_with(ev, None)
}

pub fn event_tokens_with(ev: &Event, ctx: Option<&RetainCtx>) -> i64 {
    let Ok(v) = serde_json::from_str::<Value>(&ev.payload) else {
        return 4 + tokens_of_bytes(ev.payload.len());
    };
    let mut n: i64 = 4;
    match ev.kind.as_str() {
        kind::USER | kind::STEER | kind::CONTEXT => {
            if let Some(t) = sval_opt(&v, "text") {
                n += tokens_of_bytes(t.len());
            }
            if let Some(blocks) = v.get("blocks").and_then(Value::as_array) {
                for b in blocks {
                    n += block_tokens(b);
                }
            }
        }
        kind::ASSISTANT => {
            if let Some(content) = v.get("content").and_then(Value::as_array) {
                for b in content {
                    n += block_tokens(b);
                }
            }
        }
        kind::TOOL_RESULT => {
            if let Some(c) = sval_opt(&v, "content") {
                let name = sval_opt(&v, "name").unwrap_or("");
                n += tokens_of_bytes(retain::projected_len(name, c, ev.id, ctx));
            }
        }
        _ => {
            n += tokens_of_bytes(ev.payload.len());
        }
    }
    n
}

fn block_tokens(b: &Value) -> i64 {
    match sval_opt(b, "type") {
        Some("text") => tokens_of_bytes(sval_opt(b, "text").map_or(0, str::len)),
        Some("thinking") => tokens_of_bytes(sval_opt(b, "thinking").map_or(0, str::len)),
        Some("tool_use") => {
            let name_len = sval_opt(b, "name").map_or(0, str::len);
            let input_len = b.get("input").map_or(0, |v| v.to_string().len());
            8 + tokens_of_bytes(name_len + input_len)
        }
        Some("tool_result") => {
            let c = sval_opt(b, "content").map_or(0, str::len);
            8 + tokens_of_bytes(c)
        }
        _ => tokens_of_bytes(b.to_string().len()),
    }
}

/// Estimate the context size of an event path, in tokens.
pub fn estimate_tokens(events: &[Event]) -> i64 {
    estimate_tokens_with(events, None)
}

pub fn estimate_tokens_with(events: &[Event], ctx: Option<&RetainCtx>) -> i64 {
    // Anchor: last assistant event with reported usage.
    let mut anchor: Option<usize> = None;
    for (i, ev) in events.iter().enumerate() {
        if ev.kind != kind::ASSISTANT {
            continue;
        }
        if ev.tokens_in > 0 || ev.tokens_out > 0 {
            anchor = Some(i);
        }
    }
    if let Some(i) = anchor {
        let base = events[i].tokens_in + events[i].tokens_out;
        let tail: i64 = events[i + 1..]
            .iter()
            .map(|ev| event_tokens_with(ev, ctx))
            .sum();
        return base + tail;
    }
    events.iter().map(|ev| event_tokens_with(ev, ctx)).sum()
}

/// True when the estimate reaches the compaction threshold.
pub fn over_threshold(estimate: i64, threshold: i64) -> bool {
    threshold > 0 && estimate >= threshold
}

/// Recent context a compaction keeps verbatim, at most (oi keep_tokens).
pub const KEEP_TOKENS: i64 = 20_000;

/// The current context on a path: the latest compaction (if any) and the
/// first event replayed after its summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Visible {
    /// Index of the latest compaction event.
    pub compaction: Option<usize>,
    /// Index of the first event replayed verbatim.
    pub start: usize,
}

/// Resolve the latest compaction event and the first event replayed after it.
pub fn visible(path: &[Event]) -> Visible {
    let mut i = path.len();
    while i > 0 {
        i -= 1;
        if path[i].kind != kind::COMPACTION {
            continue;
        }
        let keep_from = serde_json::from_str::<Value>(&path[i].payload)
            .ok()
            .and_then(|v| v.get("keep_from").and_then(Value::as_i64))
            .unwrap_or(0);
        let mut start = i + 1;
        if keep_from != 0
            && let Some(j) = path[..i].iter().position(|ev| ev.id == keep_from)
        {
            start = j;
        }
        return Visible {
            compaction: Some(i),
            start,
        };
    }
    Visible {
        compaction: None,
        start: 0,
    }
}

/// Events a kept range may start at: each begins a message, so no tool
/// result is separated from the call it answers.
pub fn is_boundary(ev: &Event) -> bool {
    matches!(
        ev.kind.as_str(),
        kind::USER | kind::ASSISTANT | kind::STEER | kind::CONTEXT
    )
}

/// The least a compaction keeps: the last model turn and what followed it
/// (the results it waits on), or with no model turn yet the last user
/// message. `path.len` when there is neither.
pub fn minimal_cut(path: &[Event], start: usize) -> usize {
    let mut i = path.len();
    while i > start {
        i -= 1;
        if path[i].kind == kind::ASSISTANT {
            return i;
        }
    }
    i = path.len();
    while i > start {
        i -= 1;
        if path[i].kind == kind::USER {
            return i;
        }
    }
    path.len()
}

/// Index of the first event a compaction keeps verbatim: from the minimal
/// cut, extended back over whole messages while the kept events fit
/// `budget` tokens, never before `start`.
pub fn choose_cut(path: &[Event], start: usize, budget: i64) -> usize {
    choose_cut_with(path, start, budget, None)
}

pub fn choose_cut_with(
    path: &[Event],
    start: usize,
    budget: i64,
    ctx: Option<&RetainCtx>,
) -> usize {
    let mut cut = minimal_cut(path, start);
    if cut >= path.len() {
        return cut;
    }
    let mut acc: i64 = 0;
    let mut i = path.len();
    while i > start {
        i -= 1;
        acc += event_tokens_with(&path[i], ctx);
        if acc > budget {
            break;
        }
        if i < cut && is_boundary(&path[i]) {
            cut = i;
        }
    }
    cut
}

/// How much a compaction keeps verbatim: a slice of the compaction point,
/// and never more than a quarter of the context it replaces.
pub fn keep_budget(limit: i64, estimate: i64) -> i64 {
    KEEP_TOKENS.min(limit / 8).min(estimate / 4).max(0)
}

/// True when a request of `input` plus `output` fits the window (always
/// when the window is unknown).
pub fn fits(window: i64, input: i64, output: i64) -> bool {
    window == 0 || input + output <= window
}

/// Small-window tier: windows below this use a higher trigger ratio.
pub const SMALL_WINDOW_LIMIT: i64 = 512_000;
/// Trigger ratio for windows below `SMALL_WINDOW_LIMIT` (percent).
pub const SMALL_WINDOW_RATIO: i64 = 75;
/// Trigger ratio for windows at or above `SMALL_WINDOW_LIMIT` (percent).
pub const LARGE_WINDOW_RATIO: i64 = 50;
/// Floor for the trigger, so a large window still compacts before it is
/// nearly full; never above the cap.
pub const MIN_THRESHOLD_TOKENS: i64 = 64_000;
/// Cap for the trigger as a share of the budget (percent), leaving room for
/// estimation error.
pub const MAX_THRESHOLD_RATIO: i64 = 85;

/// Trigger threshold derived from the model's context window and output cap.
/// The reserve for the response is `max_output` tokens; the ratio is 75% of
/// the window below `SMALL_WINDOW_LIMIT` and 50% at or above it, floored at
/// `MIN_THRESHOLD_TOKENS` and capped at `MAX_THRESHOLD_RATIO` of the budget.
/// When the window is unknown (`<= 0`) compaction stays disabled (0).
pub fn threshold(window: i64, max_output: u32) -> i64 {
    if window <= 0 {
        return 0;
    }
    let effective = window - i64::from(max_output);
    let budget = if effective > 0 { effective } else { window };
    let ratio = if window < SMALL_WINDOW_LIMIT {
        SMALL_WINDOW_RATIO
    } else {
        LARGE_WINDOW_RATIO
    };
    let pct = budget * ratio / 100;
    let cap = budget * MAX_THRESHOLD_RATIO / 100;
    let n = pct.max(MIN_THRESHOLD_TOKENS.min(cap));
    if n >= budget {
        return cap.min(budget - 1).max(1);
    }
    n
}

/// Estimate the visible context size on a path. With a compaction, the
/// summary message plus the events replayed from `keep_from`; otherwise
/// the anchored estimate of the whole path.
pub fn estimate_visible(path: &[Event]) -> i64 {
    estimate_visible_with(path, None)
}

pub fn estimate_visible_with(path: &[Event], ctx: Option<&RetainCtx>) -> i64 {
    let vis = visible(path);
    let Some(ci) = vis.compaction else {
        return estimate_tokens_with(path, ctx);
    };
    let rendered = render_summary(&path[ci].payload);
    let mut n = 4 + tokens_of_bytes(rendered.len());
    for (i, ev) in path.iter().enumerate().skip(vis.start) {
        if i == ci {
            continue;
        }
        n += event_tokens_with(ev, ctx);
    }
    n
}
