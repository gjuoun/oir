//! Owner-tree kill cascade (OIR-180 Steps 6 + fix1): snapshot all rows
//! owned by a session under the jobs lock, discard pending reports
//! destined to it, cancel live parents before killing children, and
//! never hold the jobs lock across shell/peer calls.

use super::registry::{is_live, lock};
use super::types::{JobKind, JobOutcome};

/// Non-silent cascade (root session stop): live bash kills keep their
/// killed result pending for a later turn; existing pending is discarded.
pub fn kill_owned_recursive(owner_sid: &str, reason: JobOutcome) {
    kill_owner(owner_sid, reason, false);
}

/// Silent cascade (child session teardown / rule 8 / disconnect):
/// killed bash rows are suppressed (notify=false, notified=true).
pub fn kill_owned_silent(owner_sid: &str, reason: JobOutcome) {
    kill_owner(owner_sid, reason, true);
}

fn kill_owner(owner_sid: &str, reason: JobOutcome, suppress: bool) {
    let _ = reason;
    let rows: Vec<(String, JobKind, bool)> = {
        let reg = lock();
        reg.jobs
            .iter()
            .filter(|(_, e)| e.owner_sid == owner_sid)
            .map(|(id, e)| (id.clone(), e.kind, is_live(e.state)))
            .collect()
    };
    // Discard every uninjected report destined to this owner, including
    // terminal child rows (B3).
    super::settle::discard_for_parent(owner_sid);
    crate::kernel::peer::discard_for_parent(owner_sid);
    crate::tools::shell::discard_for_owner(owner_sid, suppress);
    // Phase A (S3): cancel live parents and clear their steer before any
    // child kill so they cannot start new steps or spawn escape jobs.
    for (id, kind, live) in &rows {
        if !live {
            continue;
        }
        match kind {
            JobKind::Agent => crate::kernel::turn::cancel_job(id),
            JobKind::Peer => {
                let _ = crate::kernel::peer::kill_by_id(owner_sid, id);
            }
            JobKind::Bash => {}
        }
    }
    // Phase B: recurse into child sessions (silent) and kill bash rows.
    for (id, kind, live) in &rows {
        if !live {
            continue;
        }
        match kind {
            JobKind::Bash => {
                crate::tools::shell::kill_for_owner(owner_sid, id, suppress);
            }
            JobKind::Agent | JobKind::Peer => kill_owner(id, reason, true),
        }
    }
}

/// True when owner_sid has any queued/running job (notify true or false).
pub fn has_live_job(owner_sid: &str) -> bool {
    let reg = lock();
    reg.jobs
        .values()
        .any(|e| e.owner_sid == owner_sid && is_live(e.state))
}

/// Entry-point pre-kill: silent cascade over owned children plus a
/// live-only discard of the target's stale pending (B2).
pub fn pre_kill(job_id: &str) {
    kill_owned_silent(job_id, JobOutcome::Killed);
    discard_live_target(job_id);
}

/// Discard pending reports for a target only while its row is still live.
pub fn discard_live_target(job_id: &str) {
    super::settle::discard_completed_if_live(job_id);
    crate::kernel::peer::discard_completed_if_live(job_id);
}
