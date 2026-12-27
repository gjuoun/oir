//! Round capture for `type: oir` peer turns: collects per-round
//! results from the turn emit callback and derives round status.

use super::proto::{Line, UsageLine};

pub(super) struct Captured {
    pub(super) stop_reason: Option<String>,
    pub(super) is_error: bool,
    pub(super) error: Option<String>,
    pub(super) result: String,
    pub(super) usage: UsageLine,
    pub(super) cancelled: bool,
}

/// Collects per-round results from the turn emit callback; the pending
/// prompt text is consumed by the next result line.
pub(super) struct Sink {
    pub(super) rounds: Vec<(String, Captured)>,
    pub(super) pending: Option<String>,
    pub(super) error_line: Option<String>,
}

impl Sink {
    pub(super) fn push(&mut self, line: Line) {
        match line {
            Line::Result {
                stop_reason,
                is_error,
                error,
                result,
                usage,
                ..
            } => {
                if let Some(prompt) = self.pending.take() {
                    self.rounds.push((
                        prompt,
                        Captured {
                            stop_reason,
                            is_error,
                            error,
                            result,
                            usage,
                            cancelled: false,
                        },
                    ));
                }
                self.error_line = None;
            }
            Line::Error { message, .. } => self.error_line = Some(message),
            _ => {}
        }
    }

    /// Close the round that just ran. A round without a result line
    /// (for example an error in text output mode) becomes an error
    /// round unless it was cancelled; the last round records whether
    /// the cancel token was set when it ended.
    pub(super) fn close_round(&mut self, cancelled: bool) {
        if let Some(prompt) = self.pending.take() {
            let error = self.error_line.take();
            // No result line at all: an error unless this round was
            // cancelled (then the round is cancelled, error or not).
            let is_error = !cancelled;
            self.rounds.push((
                prompt,
                Captured {
                    stop_reason: cancelled.then(|| "cancelled".to_owned()),
                    is_error,
                    error,
                    result: String::new(),
                    usage: UsageLine {
                        input_tokens: 0,
                        output_tokens: 0,
                        cache_read_tokens: 0,
                        cache_write_tokens: 0,
                    },
                    cancelled,
                },
            ));
        } else {
            if let Some((_, last)) = self.rounds.last_mut() {
                last.cancelled = cancelled;
                if cancelled {
                    last.stop_reason = Some("cancelled".to_owned());
                }
            }
            self.error_line = None;
        }
    }
}

pub(super) fn round_status(cap: &Captured) -> String {
    if cap.cancelled || cap.stop_reason.as_deref() == Some("cancelled") {
        "cancelled".to_owned()
    } else if cap.is_error {
        "error".to_owned()
    } else {
        match cap.stop_reason.as_deref() {
            None | Some("" | "end_turn" | "stop") => "completed".to_owned(),
            Some(other) => other.to_owned(),
        }
    }
}
