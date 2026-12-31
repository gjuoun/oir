//! Pure v7 → v2 row mapping (OIR-198): no SQLite calls. Ordering is
//! deterministic by `(ts_ns, old_id)`; dangling references and parent
//! cycles fail closed with an error naming the offending row.

use std::collections::{HashMap, HashSet};

/// Legacy v7 session row (TEXT head/spawn_event, no aggregates).
pub(super) struct V7Session {
    pub id: String,
    pub created_ns: i64,
    pub head: Option<String>,
    pub cwd: String,
    pub title: String,
    pub parent_session: Option<String>,
    pub spawn_event: Option<String>,
    pub agent: Option<String>,
    pub name: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// Legacy v7 event row (TEXT id/parent_id, `plugin_id` dropped).
pub(super) struct V7Event {
    pub id: String,
    pub parent_id: Option<String>,
    pub session_id: String,
    pub ts_ns: i64,
    pub kind: String,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub tainted: bool,
    pub payload: Vec<u8>,
}

/// One legacy `mcp_catalog` row copied verbatim.
pub(super) struct McpRow {
    pub server: String,
    pub name: String,
    pub description: String,
    pub schema: String,
    pub fetched_ns: i64,
    pub expires_ns: i64,
    pub cache_scope: String,
    pub auth_hash: String,
}

/// Everything read out of a v7 file before mapping.
pub(super) struct LegacyData {
    pub sessions: Vec<V7Session>,
    pub events: Vec<V7Event>,
    pub blobs: Vec<(String, i64, Vec<u8>)>,
    pub projects: Vec<(String, i64, i64)>,
    pub mcp: Vec<McpRow>,
}

/// One mapped v2 session row.
pub(super) struct MappedSession {
    pub id: String,
    pub created_ns: i64,
    pub updated_ns: i64,
    pub cwd: String,
    pub title: String,
    pub agent: Option<String>,
    pub name: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub parent_session: Option<String>,
    pub spawn_event: Option<i64>,
    pub head: Option<i64>,
    pub head_seq: i64,
    pub seq_leased_until: i64,
    pub n_events: i64,
    pub tokens_in_total: i64,
    pub tokens_out_total: i64,
    pub root_session: String,
    pub profile: String,
}

/// One mapped v2 event row (job columns filled by `migrate_jobs`).
pub(super) struct MappedEvent {
    pub id: i64,
    pub session_id: String,
    pub seq: i64,
    pub parent_id: Option<i64>,
    pub depth: i64,
    pub ts_ns: i64,
    pub kind: String,
    pub job_status: Option<String>,
    pub job_ref: Option<i64>,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub tainted: bool,
    pub payload: Vec<u8>,
}

/// Fully mapped v2 rows ready to insert.
pub(super) struct Mapped {
    pub sessions: Vec<MappedSession>,
    pub events: Vec<MappedEvent>,
    pub next_event_id: i64,
}

/// Maps the legacy rows to v2 rows. `profile` is written to every
/// session row (the opening daemon's config profile, Step 4).
pub(super) fn map_rows(data: &LegacyData, profile: &str) -> Result<Mapped, String> {
    let by_id: HashMap<&str, &V7Session> =
        data.sessions.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut ordered: Vec<&V7Event> = data.events.iter().collect();
    ordered.sort_by(|a, b| (a.ts_ns, a.id.as_str()).cmp(&(b.ts_ns, b.id.as_str())));
    let mut new_of: HashMap<&str, i64> = HashMap::with_capacity(ordered.len());
    for (i, ev) in ordered.iter().enumerate() {
        let id = i64::try_from(i).map_err(|_| "too many events".to_owned())? + 1;
        new_of.insert(ev.id.as_str(), id);
        if !by_id.contains_key(ev.session_id.as_str()) {
            return Err(format!(
                "v7 event {} references missing session {}",
                ev.id, ev.session_id
            ));
        }
    }
    // parent_id via old→new id map; depths from the parent chain.
    let mut parent_of: HashMap<i64, Option<i64>> = HashMap::new();
    for ev in &ordered {
        let id = new_of[ev.id.as_str()];
        let old = ev.parent_id.as_deref().filter(|p| !p.is_empty());
        let pid = match old {
            None => None,
            Some(p) => Some(
                *new_of
                    .get(p)
                    .ok_or_else(|| format!("v7 event {} has dangling parent_id {p}", ev.id))?,
            ),
        };
        parent_of.insert(id, pid);
    }
    let mut events: Vec<MappedEvent> = Vec::with_capacity(ordered.len());
    let mut depths: HashMap<i64, i64> = HashMap::new();
    for ev in &ordered {
        let id = new_of[ev.id.as_str()];
        let depth = depth_of(id, &parent_of, &mut depths)?;
        events.push(MappedEvent {
            id,
            session_id: ev.session_id.clone(),
            seq: 0,
            parent_id: parent_of.get(&id).copied().flatten(),
            depth,
            ts_ns: ev.ts_ns,
            kind: ev.kind.clone(),
            job_status: None,
            job_ref: None,
            tokens_in: ev.tokens_in,
            tokens_out: ev.tokens_out,
            tainted: ev.tainted,
            payload: ev.payload.clone(),
        });
    }
    // Per-session seq 1..n (events are already in (ts_ns, old_id) order)
    // plus the aggregates.
    let mut seq_of: HashMap<i64, i64> = HashMap::new();
    let mut stats: HashMap<&str, (i64, i64, i64, i64)> = HashMap::new();
    for ev in &mut events {
        let st = stats.entry(ev.session_id.as_str()).or_insert((0, 0, 0, 0));
        st.0 += 1;
        ev.seq = st.0;
        st.1 += ev.tokens_in;
        st.2 += ev.tokens_out;
        st.3 = st.3.max(ev.ts_ns);
        seq_of.insert(ev.id, ev.seq);
    }
    let mut sessions = Vec::with_capacity(data.sessions.len());
    let mut roots: HashMap<String, String> = HashMap::new();
    for s in &data.sessions {
        let head = match s.head.as_deref().filter(|h| !h.is_empty()) {
            None => None,
            Some(h) => Some(
                *new_of
                    .get(h)
                    .ok_or_else(|| format!("v7 session {} has dangling head {h}", s.id))?,
            ),
        };
        let head_seq = head.and_then(|id| seq_of.get(&id).copied()).unwrap_or(0);
        let spawn_event =
            match s.spawn_event.as_deref().filter(|x| !x.is_empty()) {
                None => None,
                Some(old) => Some(*new_of.get(old).ok_or_else(|| {
                    format!("v7 session {} has dangling spawn_event {old}", s.id)
                })?),
            };
        let mut visiting = HashSet::new();
        let root_session = root_of(&s.id, &by_id, &mut roots, &mut visiting)?;
        let (n, tin, tout, max_ts) = stats.get(s.id.as_str()).copied().unwrap_or((0, 0, 0, 0));
        sessions.push(MappedSession {
            id: s.id.clone(),
            created_ns: s.created_ns,
            updated_ns: if n == 0 { s.created_ns } else { max_ts },
            cwd: s.cwd.clone(),
            title: s.title.clone(),
            agent: non_empty(s.agent.as_deref()),
            name: non_empty(s.name.as_deref()),
            model: non_empty(s.model.as_deref()),
            effort: non_empty(s.effort.as_deref()),
            parent_session: non_empty(s.parent_session.as_deref()),
            spawn_event,
            head,
            head_seq,
            seq_leased_until: n,
            n_events: n,
            tokens_in_total: tin,
            tokens_out_total: tout,
            root_session,
            profile: profile.to_owned(),
        });
    }
    let next_event_id = i64::try_from(events.len()).map_err(|_| "too many events".to_owned())? + 1;
    Ok(Mapped {
        sessions,
        events,
        next_event_id,
    })
}

fn non_empty(v: Option<&str>) -> Option<String> {
    v.filter(|s| !s.is_empty()).map(str::to_owned)
}

/// Depth of event `eid`: parent depth + 1, roots 0; memoized.
fn depth_of(
    eid: i64,
    parent_of: &HashMap<i64, Option<i64>>,
    depths: &mut HashMap<i64, i64>,
) -> Result<i64, String> {
    if let Some(d) = depths.get(&eid) {
        return Ok(*d);
    }
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    let mut cur = eid;
    let base = loop {
        if let Some(d) = depths.get(&cur) {
            break *d;
        }
        if !seen.insert(cur) {
            return Err(format!("v7 event tree has a parent cycle at event {cur}"));
        }
        chain.push(cur);
        match parent_of.get(&cur).copied().flatten() {
            Some(p) => cur = p,
            None => break -1,
        }
    };
    let mut d = base;
    for node in chain.into_iter().rev() {
        d += 1;
        depths.insert(node, d);
    }
    depths
        .get(&eid)
        .copied()
        .ok_or_else(|| "depth missing".to_owned())
}

/// Walks `parent_session` to the root (self for roots), memoized.
fn root_of(
    sid: &str,
    sessions: &HashMap<&str, &V7Session>,
    resolved: &mut HashMap<String, String>,
    visiting: &mut HashSet<String>,
) -> Result<String, String> {
    if let Some(root) = resolved.get(sid) {
        return Ok(root.clone());
    }
    if !visiting.insert(sid.to_owned()) {
        return Err(format!("v7 session parent chain has a cycle at {sid}"));
    }
    let Some(s) = sessions.get(sid) else {
        return Err(format!(
            "v7 session parent chain references missing session {sid}"
        ));
    };
    let parent = s.parent_session.as_deref().filter(|p| !p.is_empty());
    let root = match parent {
        None => sid.to_owned(),
        Some(p) => root_of(p, sessions, resolved, visiting)?,
    };
    visiting.remove(sid);
    resolved.insert(sid.to_owned(), root.clone());
    Ok(root)
}
