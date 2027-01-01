use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::OptionalExtension;

use super::StoreError;
use super::types::{Event, SessionInfo};

pub(super) const EVENT_COLS: &str = "id, session_id, seq, parent_id, depth, ts_ns, kind,     job_status, job_ref, tokens_in, tokens_out, cost_micro, tainted, payload";

pub(super) fn read_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<Event> {
    let payload: Vec<u8> = row.get(13)?;
    Ok(Event {
        id: row.get(0)?,
        session_id: row.get(1)?,
        seq: row.get(2)?,
        parent_id: row.get(3)?,
        depth: row.get(4)?,
        ts_ns: row.get(5)?,
        kind: row.get(6)?,
        job_status: row.get(7)?,
        job_ref: row.get(8)?,
        tokens_in: row.get(9)?,
        tokens_out: row.get(10)?,
        cost_micro: row.get(11)?,
        tainted: row.get::<_, i64>(12)? != 0,
        payload: String::from_utf8_lossy(&payload).into_owned(),
    })
}

pub(super) const SESSION_COLS: &str = "SELECT id, created_ns, updated_ns, head, head_seq, cwd,     title, n_events, tokens_in_total, tokens_out_total, cost_micro_total,     parent_session, spawn_event, agent, name, model, effort, root_session, profile FROM sessions";

pub(super) fn read_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionInfo> {
    Ok(SessionInfo {
        id: row.get(0)?,
        created_ns: row.get(1)?,
        updated_ns: row.get(2)?,
        head: row.get(3)?,
        head_seq: row.get(4)?,
        cwd: row.get(5)?,
        title: row.get(6)?,
        n_events: row.get(7)?,
        tokens_in_total: row.get(8)?,
        tokens_out_total: row.get(9)?,
        cost_micro_total: row.get(10)?,
        parent_session: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
        spawn_event: row.get(12)?,
        agent: row.get::<_, Option<String>>(13)?.unwrap_or_default(),
        name: row.get::<_, Option<String>>(14)?.unwrap_or_default(),
        model: row.get::<_, Option<String>>(15)?.unwrap_or_default(),
        effort: row.get::<_, Option<String>>(16)?.unwrap_or_default(),
        root_session: row.get(17)?,
        profile: row
            .get::<_, Option<String>>(18)?
            .unwrap_or_else(|| "default".to_owned()),
    })
}

/// One optional single-column query result.
pub(super) fn query_col<T>(
    conn: &rusqlite::Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Option<T>, StoreError>
where
    T: rusqlite::types::FromSql,
{
    Ok(conn.query_row(sql, params, |r| r.get(0)).optional()?)
}

pub(super) fn non_empty(s: &str) -> Option<&str> {
    if s.is_empty() { None } else { Some(s) }
}

/// Nanoseconds since the Unix epoch.
pub(super) fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn next_random() -> u32 {
    static STATE: OnceLock<AtomicU64> = OnceLock::new();
    let state = STATE.get_or_init(|| {
        let mut seed = [0u8; 8];
        let seeded = std::fs::File::open("/dev/urandom")
            .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut seed))
            .is_ok();
        let value = if seeded {
            u64::from_le_bytes(seed)
        } else {
            let nanos = u64::try_from(now_ns()).unwrap_or(0);
            nanos ^ u64::from(std::process::id()).rotate_left(17)
        };
        AtomicU64::new(mix64(value))
    });
    let value = mix64(state.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed));
    let le = value.to_le_bytes();
    u32::from_le_bytes([le[4], le[5], le[6], le[7]])
}

/// Short random session id: `s_` + 6 base36 chars (8 chars total).
/// Not time-ordered; uniqueness is enforced by the caller against the store.
pub(super) fn new_session_id() -> String {
    const ALPHABET: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut id = String::with_capacity(8);
    id.push_str("s_");
    for _ in 0..6 {
        let idx = usize::try_from(next_random() % 36).unwrap_or(0);
        id.push(char::from(ALPHABET[idx]));
    }
    id
}
