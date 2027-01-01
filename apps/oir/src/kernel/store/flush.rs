use rusqlite::{Connection, TransactionBehavior, params};

use super::StoreError;
use super::batch::{PendingEvent, State};
use super::leases::{GLOBAL_BLOCK, LeaseRenewals, SEQ_BLOCK, SessAgg};
use super::types::Event;

impl State {
    /// One BEGIN IMMEDIATE tx (or the open fresh-DB DDL txn): insert pending,
    /// aggregate UPDATEs, lease renewals; memory windows update only after
    /// commit. Empty pending still renews.
    pub(super) fn flush_locked(&mut self) -> Result<(), StoreError> {
        if let Some(msg) = self.sticky.clone() {
            return Err(StoreError::Io(std::io::Error::other(msg)));
        }
        // Renew the durable counter block in this transaction when ids
        // past it were allocated (they become durable only here), when
        // the in-memory window is exhausted, or when an explicit flush
        // finds nothing allocated yet (reserve the first block).
        let global_needed = self.schema_pending
            || self.global_exhausted()
            || self.ev_next - 1 > self.ev_durable_until
            || (self.pending.is_empty() && self.ev_next - 1 == self.ev_durable_until);
        let sess_needed = self.exhausted_sessions();
        if self.pending.is_empty() && !global_needed && sess_needed.is_empty() {
            self.deadline = None;
            return Ok(());
        }
        match self.write_pending(global_needed, &sess_needed) {
            Ok(LeaseRenewals {
                global_until,
                sess_until,
            }) => {
                if let Some(until) = global_until {
                    self.ev_leased_until = until;
                    self.ev_durable_until = until;
                }
                for (sid, until) in sess_until {
                    if let Some(c) = self.sessions.get_mut(&sid) {
                        c.leased_until = until;
                    }
                }
                for c in self.sessions.values_mut() {
                    c.reset_pending();
                }
                // Publish point (OIR-189): the flush transaction has
                // committed, so every pending event is now durable.
                // Broadcast to subscribers under the state lock — send
                // is non-blocking and runs no subscriber code, so a
                // dropped/slow/absent observer can neither abort nor
                // block this flush (or the appending turn).
                let committed: Vec<Event> = self.pending.iter().map(|p| p.ev.clone()).collect();
                self.pending.clear();
                self.deadline = None;
                for ev in &committed {
                    self.hub.publish(ev);
                }
                Ok(())
            }
            Err(err) => {
                self.sticky = Some(err.to_string());
                Err(err)
            }
        }
    }

    fn write_pending(
        &mut self,
        global_needed: bool,
        sess_needed: &[String],
    ) -> Result<LeaseRenewals, StoreError> {
        // Snapshot per-touched-session aggregates from the caches.
        let mut touched: Vec<String> = Vec::new();
        for p in &self.pending {
            if !touched.contains(&p.ev.session_id) {
                touched.push(p.ev.session_id.clone());
            }
        }
        let aggs: Vec<SessAgg> = touched
            .iter()
            .map(|sid| {
                let c = self.sessions.get(sid);
                (
                    sid.clone(),
                    c.and_then(|c| c.head),
                    c.map_or(0, |c| c.head_seq),
                    c.map_or(0, |c| c.pend_n),
                    c.map_or(0, |c| c.pend_tok_in),
                    c.map_or(0, |c| c.pend_tok_out),
                    c.map_or(0, |c| c.pend_cost),
                    c.map_or(0, |c| c.pend_updated_ns),
                )
            })
            .collect();
        // Fresh stores have an empty jobs projection: skip its UPDATE
        // until a spawn/job_ref event actually flushes.
        let run_jobs = self.has_jobs || self.pending.iter().any(super::jobs::is_job_event);
        self.has_jobs = run_jobs;
        if self.schema_pending {
            let renewals = Self::write_into(
                &self.conn,
                &self.pending,
                &aggs,
                global_needed,
                sess_needed,
                run_jobs,
            )?;
            self.conn.execute_batch("COMMIT;")?;
            self.schema_pending = false;
            self.conn.execute_batch("PRAGMA journal_mode = WAL;")?;
            return Ok(renewals);
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let renewals = Self::write_into(
            &tx,
            &self.pending,
            &aggs,
            global_needed,
            sess_needed,
            run_jobs,
        )?;
        tx.commit()?;
        Ok(renewals)
    }

    fn write_into(
        conn: &Connection,
        pending: &[PendingEvent],
        aggs: &[SessAgg],
        global_needed: bool,
        sess_needed: &[String],
        run_jobs: bool,
    ) -> Result<LeaseRenewals, StoreError> {
        {
            let mut insert = conn.prepare_cached(
                "INSERT INTO events(id, session_id, seq, parent_id, depth, ts_ns, kind,                  job_status, job_ref, tokens_in, tokens_out, cost_micro, tainted, payload)                  VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )?;
            for p in pending {
                let ev = &p.ev;
                insert.execute(params![
                    ev.id,
                    ev.session_id.as_str(),
                    ev.seq,
                    ev.parent_id,
                    ev.depth,
                    ev.ts_ns,
                    ev.kind.as_str(),
                    ev.job_status.as_deref(),
                    ev.job_ref,
                    ev.tokens_in,
                    ev.tokens_out,
                    ev.cost_micro,
                    ev.tainted,
                    ev.payload.as_bytes(),
                ])?;
            }
        }
        {
            let mut update = conn.prepare_cached(
                "UPDATE sessions SET head = ?1, head_seq = ?2,                  n_events = n_events + ?3, tokens_in_total = tokens_in_total + ?4,                  tokens_out_total = tokens_out_total + ?5,                  cost_micro_total = cost_micro_total + ?6,                  updated_ns = MAX(updated_ns, ?7) WHERE id = ?8",
            )?;
            for (sid, head, head_seq, n, ti, to, cost, upd) in aggs {
                update.execute(params![head, head_seq, n, ti, to, cost, upd, sid])?;
            }
        }
        if run_jobs {
            super::jobs::apply_jobs(conn, pending)?;
        }
        let global_until = if global_needed {
            let start: i64 = conn.query_row(
                "UPDATE counters SET next_value = next_value + ?1 WHERE name = 'event_id'
            RETURNING next_value - ?1",
                params![GLOBAL_BLOCK],
                |r| r.get(0),
            )?;
            Some(start + GLOBAL_BLOCK - 1)
        } else {
            None
        };
        let mut sess_until = Vec::new();
        for sid in sess_needed {
            let until: i64 = conn.query_row(
                "UPDATE sessions SET seq_leased_until = seq_leased_until + ?2 WHERE id = ?1
            RETURNING seq_leased_until",
                params![sid, SEQ_BLOCK],
                |r| r.get(0),
            )?;
            sess_until.push((sid.clone(), until));
        }
        Ok(LeaseRenewals {
            global_until,
            sess_until,
        })
    }
}
