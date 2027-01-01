use rusqlite::{OptionalExtension, params};

use super::StoreError;
use super::batch::State;

pub(super) const GLOBAL_BLOCK: i64 = 4096;
pub(super) const SEQ_BLOCK: i64 = 256;

type SessionHeadRow = (String, Option<i64>, i64, i64);

/// One touched-session aggregate snapshot for the flush UPDATE:
/// (session id, live head, live head_seq, delta n/tokens/cost, peak ts).
pub(super) type SessAgg = (String, Option<i64>, i64, i64, i64, i64, i64, i64);

/// Lease windows renewed inside a flush transaction, applied to the
/// in-memory state only after that transaction commits.
pub(super) struct LeaseRenewals {
    pub(super) global_until: Option<i64>,
    pub(super) sess_until: Vec<(String, i64)>,
}

/// Per-session live cache: head position, seq lease window and the
/// pending (not yet flushed) aggregate deltas overlaid on reads.
#[derive(Debug, Clone)]
pub(super) struct SessCache {
    pub(super) head: Option<i64>,
    pub(super) head_seq: i64,
    pub(super) head_depth: i64,
    pub(super) next_seq: i64,
    pub(super) leased_until: i64,
    pub(super) pend_n: i64,
    pub(super) pend_tok_in: i64,
    pub(super) pend_tok_out: i64,
    pub(super) pend_cost: i64,
    pub(super) pend_updated_ns: i64,
}

impl SessCache {
    /// Fresh session: first seq block (256) is leased at creation.
    pub(super) fn fresh(head: Option<i64>, head_depth: i64) -> Self {
        SessCache {
            head,
            head_seq: 0,
            head_depth,
            next_seq: 1,
            leased_until: SEQ_BLOCK,
            pend_n: 0,
            pend_tok_in: 0,
            pend_tok_out: 0,
            pend_cost: 0,
            pend_updated_ns: 0,
        }
    }

    /// Reopened session: never MAX(seq); start past the durable lease
    /// high-water mark so the first append renews instead of reissuing.
    pub(super) fn reopened(
        head: Option<i64>,
        head_seq: i64,
        head_depth: i64,
        seq_leased_until: i64,
    ) -> Self {
        SessCache {
            head,
            head_seq,
            head_depth,
            next_seq: seq_leased_until + 1,
            leased_until: seq_leased_until,
            pend_n: 0,
            pend_tok_in: 0,
            pend_tok_out: 0,
            pend_cost: 0,
            pend_updated_ns: 0,
        }
    }

    pub(super) fn reset_pending(&mut self) {
        self.pend_n = 0;
        self.pend_tok_in = 0;
        self.pend_tok_out = 0;
        self.pend_cost = 0;
        self.pend_updated_ns = 0;
    }
}

impl State {
    pub(super) fn global_exhausted(&self) -> bool {
        self.ev_next > self.ev_leased_until
    }

    pub(super) fn exhausted_sessions(&self) -> Vec<String> {
        self.sessions
            .iter()
            .filter(|(_, c)| c.next_seq > c.leased_until)
            .map(|(sid, _)| sid.clone())
            .collect()
    }

    /// Depth of an event by id: pending overlay first, then the DB.
    /// -1 when the event is unknown (no head).
    pub(super) fn head_depth_for(&self, head: Option<i64>) -> Result<i64, StoreError> {
        let Some(id) = head else { return Ok(-1) };
        if let Some(p) = self.pending.iter().find(|p| p.ev.id == id) {
            return Ok(p.ev.depth);
        }
        let depth: Option<i64> = self
            .conn
            .query_row("SELECT depth FROM events WHERE id = ?1", params![id], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(depth.unwrap_or(-1))
    }

    /// Resolves a session id (exact, then alias, then prefix) to its
    /// canonical id, seeding the SessCache from the DB on first use.
    pub(super) fn resolve_session(&mut self, sid: &str) -> Result<Option<String>, StoreError> {
        if let Some(c) = self.aliases.get(sid).cloned()
            && self.sessions.contains_key(&c)
        {
            return Ok(Some(c));
        }
        if self.sessions.contains_key(sid) {
            return Ok(Some(sid.to_string()));
        }
        let Some(row) = self.lookup_session_db(sid)? else {
            return Ok(None);
        };
        let (canonical, head, head_seq, seq_leased_until) = row;
        let head_depth = self.head_depth_for(head)?;
        let __g1 = canonical.clone();
        let __g2 = SessCache::reopened(head, head_seq, head_depth, seq_leased_until);
        self.sessions.insert(__g1, __g2);
        self.aliases.insert(sid.to_string(), canonical.clone());
        Ok(Some(canonical))
    }

    fn lookup_session_db(&self, id: &str) -> Result<Option<SessionHeadRow>, StoreError> {
        if id.is_empty() {
            return Ok(None);
        }
        let exact = self
            .conn
            .query_row(
                "SELECT id, head, head_seq, seq_leased_until FROM sessions WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        if exact.is_some() {
            return Ok(exact);
        }
        let prefix = format!("{id}%");
        self.conn
            .query_row(
                "SELECT id, head, head_seq, seq_leased_until FROM sessions WHERE id LIKE ?1                  ORDER BY created_ns DESC, id DESC LIMIT 1",
                params![prefix],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(StoreError::from)
    }
}
