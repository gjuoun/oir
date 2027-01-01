//! Read-only history interfaces (OIR-189) for the HTTP layer (t04):
//! session summary, seq-cursor event pages, and the job tree. These
//! never mutate beyond the flush that `jobs_for_root` already performs
//! to make pending spawns visible.

use std::collections::{HashMap, HashSet};

use super::Store;
use super::StoreError;
use super::types::{Event, JobInfo, SessionInfo};

/// Session summary row: the history-facing shape of a session (exact
/// id lookup and prefix lookup behave like `get_session`, pending
/// overlay applied).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SessionSummary {
    pub id: String,
    pub created_ns: i64,
    pub updated_ns: i64,
    pub head: Option<i64>,
    pub head_seq: i64,
    pub cwd: String,
    pub title: String,
    pub n_events: i64,
    pub parent_session: String,
    pub root_session: String,
    pub spawn_event: Option<i64>,
    pub agent: String,
    pub name: String,
    pub model: String,
    pub effort: String,
    pub tokens_in_total: i64,
    pub tokens_out_total: i64,
    pub cost_micro_total: i64,
}

impl From<SessionInfo> for SessionSummary {
    fn from(s: SessionInfo) -> Self {
        SessionSummary {
            id: s.id,
            created_ns: s.created_ns,
            updated_ns: s.updated_ns,
            head: s.head,
            head_seq: s.head_seq,
            cwd: s.cwd,
            title: s.title,
            n_events: s.n_events,
            parent_session: s.parent_session,
            root_session: s.root_session,
            spawn_event: s.spawn_event,
            agent: s.agent,
            name: s.name,
            model: s.model,
            effort: s.effort,
            tokens_in_total: s.tokens_in_total,
            tokens_out_total: s.tokens_out_total,
            cost_micro_total: s.cost_micro_total,
        }
    }
}

/// Cursor `(session_id, seq)` for history/resume reads: pass
/// `next_cursor` of one page as the `since_seq` of the next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCursor {
    pub session_id: String,
    pub seq: i64,
}

impl HistoryCursor {
    pub fn new(session_id: impl Into<String>, seq: i64) -> Self {
        HistoryCursor {
            session_id: session_id.into(),
            seq,
        }
    }
}

/// One seq-cursor page of a session's events (`seq > since_seq`,
/// ascending, at most `limit` events).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventsPage {
    pub events: Vec<Event>,
    /// Resume cursor: the last returned event's `(session_id, seq)`,
    /// or the input cursor when the page is empty.
    pub next_cursor: HistoryCursor,
    /// True when more events exist after this page.
    pub has_more: bool,
}

/// One job in the nested tree: its jobs-projection row, the child
/// session summary when the job owns one, and jobs spawned from that
/// child session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobTreeNode {
    pub job: JobInfo,
    pub session: Option<SessionSummary>,
    pub children: Vec<JobTreeNode>,
}

/// Job tree for one root session: the flat `jobs_for_root` rows, the
/// root + child session summaries, and the same jobs nested by
/// parent/child session. Jobs whose intermediate spawn has no jobs
/// row (detached gap) still appear in `jobs`/`sessions` but cannot be
/// nested under a parent node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobTree {
    pub root_session: String,
    pub root: Option<SessionSummary>,
    /// Root summary first, then each job's child session (deduplicated).
    pub sessions: Vec<SessionSummary>,
    /// Flat jobs in creation order (`jobs_for_root`).
    pub jobs: Vec<JobInfo>,
    /// Top-level jobs (parent = root), each with nested children.
    pub tree: Vec<JobTreeNode>,
}

impl Store {
    /// Summary for one session (exact id, then prefix; `None` absent).
    pub fn session_summary(&self, sid: &str) -> Result<Option<SessionSummary>, StoreError> {
        Ok(self.get_session(sid)?.map(SessionSummary::from))
    }

    /// One page of events after `since_seq` (exclusive, ordered by
    /// seq): fetches `limit + 1` so `has_more` is exact; `next_cursor`
    /// advances to the last returned seq (unchanged on an empty page,
    /// and stays at `since_seq` for `limit == 0`).
    pub fn history_events(
        &self,
        sid: &str,
        since_seq: i64,
        limit: usize,
    ) -> Result<EventsPage, StoreError> {
        let __c1 = self.get_session(sid)?;
        let canonical = __c1.map_or_else(|| sid.to_string(), |s| s.id);
        let probe = limit.saturating_add(1);
        let mut fetched = self.events_after_seq(&canonical, since_seq, probe)?;
        let has_more = fetched.len() > limit;
        fetched.truncate(limit);
        let last_seq = fetched.last().map_or(since_seq, |e| e.seq);
        Ok(EventsPage {
            events: fetched,
            next_cursor: HistoryCursor::new(canonical, last_seq),
            has_more,
        })
    }

    /// Job tree under one root session (see [`JobTree`]). Accepts an
    /// exact or prefix session id like `get_session`.
    pub fn job_tree(&self, root_sid: &str) -> Result<JobTree, StoreError> {
        let root = self.session_summary(root_sid)?;
        let canonical = root
            .as_ref()
            .map_or_else(|| root_sid.to_string(), |r| r.id.clone());
        let jobs = self.jobs_for_root(&canonical)?;
        let mut by_id: HashMap<String, SessionSummary> = HashMap::new();
        let mut sessions: Vec<SessionSummary> = Vec::new();
        if let Some(r) = &root {
            by_id.insert(r.id.clone(), r.clone());
            sessions.push(r.clone());
        }
        for job in &jobs {
            let Some(child_id) = &job.session_id else {
                continue;
            };
            if by_id.contains_key(child_id) {
                continue;
            }
            if let Some(s) = self.session_summary(child_id)? {
                by_id.insert(s.id.clone(), s.clone());
                sessions.push(s);
            }
        }
        let mut visited: HashSet<i64> = HashSet::new();
        let tree = build_level(&canonical, &jobs, &by_id, &mut visited);
        Ok(JobTree {
            root_session: canonical,
            root,
            sessions,
            jobs,
            tree,
        })
    }
}

fn build_level(
    parent_session: &str,
    jobs: &[JobInfo],
    by_id: &HashMap<String, SessionSummary>,
    visited: &mut HashSet<i64>,
) -> Vec<JobTreeNode> {
    let mut out = Vec::new();
    for job in jobs.iter().filter(|j| j.parent_session == parent_session) {
        if !visited.insert(job.spawn_event_id) {
            continue;
        }
        let session = job
            .session_id
            .as_ref()
            .and_then(|id| by_id.get(id).cloned());
        let children = match &job.session_id {
            Some(child_id) => build_level(child_id, jobs, by_id, visited),
            None => Vec::new(),
        };
        out.push(JobTreeNode {
            job: job.clone(),
            session,
            children,
        });
    }
    out
}
