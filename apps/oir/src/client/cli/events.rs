//! JSON output lines for the CLI (result + stream-json events).

use crate::client::daemon::proto::{CostLine, Line, UsageLine, encode_line};
use crate::kernel::cost::CostBreakdown;
use crate::kernel::llm::Usage;
use crate::kernel::stats::SessionStats;
use crate::kernel::turn::TurnEvent;

/// Result metadata: model id, display name, and computed cost.
pub(crate) struct ResultMeta<'a> {
    pub model: &'a str,
    pub model_name: &'a str,
    pub cost: CostBreakdown,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn result_json_line(
    session_id: &str,
    meta: &ResultMeta<'_>,
    stop_reason: Option<&str>,
    is_error: bool,
    error: Option<&str>,
    result: &str,
    report_path: &str,
    steps: usize,
    stats: &SessionStats,
    usage: &Usage,
) -> String {
    let line = Line::Result {
        session_id: session_id.to_owned(),
        model: meta.model.to_owned(),
        model_name: meta.model_name.to_owned(),
        stop_reason: stop_reason.map(str::to_owned),
        is_error,
        error: error.map(str::to_owned),
        result: result.to_owned(),
        report_path: report_path.to_owned(),
        steps,
        stats: stats.clone(),
        usage: UsageLine::from(usage),
        cost: CostLine::from(&meta.cost),
    };
    encode_line(&line).unwrap_or_default()
}

pub(crate) fn stream_event_line(session_id: &str, event: &TurnEvent) -> String {
    encode_line(&Line::from_event(session_id, event)).unwrap_or_default()
}
