//! Incremental event deltas for stats (append-only head paths): a
//! snapshot mark is taken before a turn and the events appended after it
//! are read with one indexed query when no rewind happened in between.

use super::types::{Event, HeadMark};
use super::{Store, StoreError};

impl Store {
    /// Snapshot for [`Store::events_since_mark`]: the session head seq, an
    /// append-tip flag and the store's rewind epoch.
    pub fn head_mark(&self, sid: &str) -> Result<HeadMark, StoreError> {
        let mut state = self.lock_state();
        let Some(canonical) = state.resolve_session(sid)? else {
            return Ok(HeadMark {
                seq: 0,
                epoch: state.rewinds,
                tip: false,
            });
        };
        let (seq, tip) = state
            .sessions
            .get(&canonical)
            .map_or((0, false), |c| (c.head_seq, c.head_seq + 1 == c.next_seq));
        Ok(HeadMark {
            seq,
            epoch: state.rewinds,
            tip,
        })
    }

    /// Events appended to `sid` after `mark` when the head path only grew
    /// since then (the mark was at the append tip and no rewind happened);
    /// `None` when the caller must fall back to a full head-path snapshot.
    pub fn events_since_mark(
        &self,
        sid: &str,
        mark: HeadMark,
    ) -> Result<Option<Vec<Event>>, StoreError> {
        let mut state = self.lock_state();
        if state.rewinds != mark.epoch {
            return Ok(None);
        }
        let Some(canonical) = state.resolve_session(sid)? else {
            return Ok(None);
        };
        let Some(c) = state.sessions.get(&canonical) else {
            return Ok(None);
        };
        if !mark.tip || c.head_seq < mark.seq {
            return Ok(None);
        }
        let mut out = state.events_after_seq_db(&canonical, mark.seq)?;
        for p in &state.pending {
            if p.ev.session_id == canonical && p.ev.seq > mark.seq {
                out.push(p.ev.clone());
            }
        }
        out.sort_by_key(|e| e.seq);
        Ok(Some(out))
    }
}
