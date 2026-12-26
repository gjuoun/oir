use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::types::{Event, SessionInfo};

pub(super) const EVENT_COLS: &str =
    "id, parent_id, session_id, ts_ns, kind, plugin_id, tokens_in, tokens_out, tainted, payload";

pub(super) fn read_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<Event> {
    let payload: Vec<u8> = row.get(9)?;
    Ok(Event {
        id: row.get(0)?,
        parent_id: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
        session_id: row.get(2)?,
        ts_ns: row.get(3)?,
        kind: row.get(4)?,
        plugin_id: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
        tokens_in: row.get(6)?,
        tokens_out: row.get(7)?,
        tainted: row.get::<_, i64>(8)? != 0,
        payload: String::from_utf8_lossy(&payload).into_owned(),
    })
}

pub(super) const SESSION_COLS: &str = "SELECT id, created_ns, head, cwd, title, \
    (SELECT COUNT(*) FROM events WHERE session_id = sessions.id), \
    parent_session, spawn_event, agent, \
    COALESCE((SELECT MAX(ts_ns) FROM events WHERE session_id = sessions.id), created_ns) \
    FROM sessions";

pub(super) fn read_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionInfo> {
    Ok(SessionInfo {
        id: row.get(0)?,
        created_ns: row.get(1)?,
        updated_ns: row.get(9)?,
        head: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        cwd: row.get(3)?,
        title: row.get(4)?,
        n_events: row.get(5)?,
        parent_session: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
        spawn_event: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
        agent: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
    })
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

/// Time-ordered id: `{prefix}{ts_ns:016x}{4 random bytes:08x}`.
pub(super) fn new_id(prefix: &str) -> String {
    let mut rnd = [0u8; 4];
    let from_urandom = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut rnd))
        .is_ok();
    if !from_urandom {
        static FALLBACK: AtomicU64 = AtomicU64::new(0);
        let n = FALLBACK.fetch_add(1, Ordering::Relaxed);
        let mixed = u64::from(std::process::id()).rotate_left(32) ^ n;
        let le = mixed.to_le_bytes();
        rnd = [le[0], le[1], le[2], le[3]];
    }
    let ts = u64::try_from(now_ns()).unwrap_or(0);
    format!("{prefix}{ts:016x}{:08x}", u32::from_be_bytes(rnd))
}
