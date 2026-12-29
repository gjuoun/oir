use std::sync::OnceLock;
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
    parent_session, spawn_event, agent, name, COALESCE(model, ''), COALESCE(effort, ''), \
    COALESCE((SELECT MAX(ts_ns) FROM events WHERE session_id = sessions.id), created_ns) \
    FROM sessions";

pub(super) fn read_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionInfo> {
    Ok(SessionInfo {
        id: row.get(0)?,
        created_ns: row.get(1)?,
        updated_ns: row.get(12)?,
        head: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        cwd: row.get(3)?,
        title: row.get(4)?,
        n_events: row.get(5)?,
        parent_session: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
        spawn_event: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
        agent: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
        name: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
        model: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
        effort: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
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

fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Process-wide SplitMix64 stream seeded once from /dev/urandom, so session
/// ids no longer open and read the device per session.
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

/// Time-ordered id: `{prefix}{ts_ns:016x}{4 random bytes:08x}` (events only).
pub(super) fn new_id(prefix: &str) -> String {
    let ts = u64::try_from(now_ns()).unwrap_or(0);
    format!("{prefix}{ts:016x}{:08x}", next_random())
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
