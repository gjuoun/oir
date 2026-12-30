//! Row/detail projections split from registry for the 300-line gate.

use super::registry::Entry;
use super::types::{JobDetail, JobRow};

pub(super) fn elapsed(entry: &Entry) -> u64 {
    entry
        .finished_elapsed_ms
        .unwrap_or_else(|| u64::try_from(entry.started.elapsed().as_millis()).unwrap_or(u64::MAX))
}

pub(super) fn row_of(id: &str, entry: &Entry) -> JobRow {
    JobRow {
        id: id.to_owned(),
        kind: entry.kind,
        state: entry.state,
        elapsed_ms: elapsed(entry),
        name: entry.name.clone(),
        notify: entry.notify,
        owner_sid: entry.owner_sid.clone(),
    }
}

pub(super) fn detail_of(id: &str, entry: &Entry) -> JobDetail {
    JobDetail {
        id: id.to_owned(),
        kind: entry.kind,
        state: entry.state,
        elapsed_ms: elapsed(entry),
        name: entry.name.clone(),
        notify: entry.notify,
        owner_sid: entry.owner_sid.clone(),
        tail: entry.tail.clone(),
        outcome: entry.outcome,
        exit_code: entry.exit_code,
        transcript: entry.transcript.clone(),
        timeout_ms: entry.timeout_ms,
    }
}
