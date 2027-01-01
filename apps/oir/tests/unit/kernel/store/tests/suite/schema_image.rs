//! Schema image fidelity (OIR-212): the pre-built `schema_v2.z` image must
//! match a database created by `SCHEMA` in raw file bytes (apart from the
//! SQLite library version stamp), sqlite_master rows, pragmas and seed rows.
//!
//! Regenerate `schema_v2.z` after editing `SCHEMA`:
//! `cargo test -p oir --lib regenerate_schema_v2_z -- --ignored`
use super::*;

const IMAGE_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/kernel/store/schema_v2.z");
/// Header bytes 96..100 hold the SQLite library version that wrote the file.
/// The committed image must open under any system sqlite (macOS links the
/// system libsqlite3), so that 4-byte stamp alone is not compared.
const SQLITE_VERSION: std::ops::Range<usize> = 96..100;

fn le_u32_at(buf: &[u8], pos: &mut usize) -> u32 {
    let v = u32::from_le_bytes(buf[*pos..*pos + 4].try_into().unwrap());
    *pos += 4;
    v
}

/// Decodes the sparse image: `<size u32><runs u32>` then
/// `<offset u32><len u16><bytes>` per run, zlib-compressed.
fn decode_image(compressed: &[u8]) -> Vec<u8> {
    let payload = miniz_oxide::inflate::decompress_to_vec_zlib(compressed).unwrap();
    let mut pos = 0;
    let size = usize::try_from(le_u32_at(&payload, &mut pos)).unwrap();
    let runs = le_u32_at(&payload, &mut pos);
    let mut out = vec![0u8; size];
    for _ in 0..runs {
        let off = usize::try_from(le_u32_at(&payload, &mut pos)).unwrap();
        let len = usize::from(u16::from_le_bytes(
            payload[pos..pos + 2].try_into().unwrap(),
        ));
        pos += 2;
        out[off..off + len].copy_from_slice(&payload[pos..pos + len]);
        pos += len;
    }
    assert_eq!(pos, payload.len(), "trailing bytes in image payload");
    out
}

/// Inverse of [`decode_image`]: contiguous nonzero byte runs, split at
/// `u16::MAX`, zlib level 6.
fn encode_image(file: &[u8]) -> Vec<u8> {
    let mut runs: Vec<(u32, &[u8])> = Vec::new();
    let mut i = 0;
    while i < file.len() {
        if file[i] == 0 {
            i += 1;
            continue;
        }
        let start = i;
        while i < file.len() && file[i] != 0 {
            i += 1;
        }
        let mut chunk = &file[start..i];
        let mut off = u32::try_from(start).unwrap();
        while !chunk.is_empty() {
            let n = chunk.len().min(usize::from(u16::MAX));
            runs.push((off, &chunk[..n]));
            off = off.checked_add(u32::try_from(n).unwrap()).unwrap();
            chunk = &chunk[n..];
        }
    }
    let mut payload = u32::try_from(file.len()).unwrap().to_le_bytes().to_vec();
    payload.extend_from_slice(&u32::try_from(runs.len()).unwrap().to_le_bytes());
    for (off, bytes) in runs {
        payload.extend_from_slice(&off.to_le_bytes());
        payload.extend_from_slice(&u16::try_from(bytes.len()).unwrap().to_le_bytes());
        payload.extend_from_slice(bytes);
    }
    miniz_oxide::deflate::compress_to_vec_zlib(&payload, 6)
}

/// Builds a reference database exactly like the v==0 DDL path of
/// `Store::open`: page_size + WAL first, then the pre-`COMMIT` portion of
/// `SCHEMA` (the post-`COMMIT` tail never runs in production), committed
/// explicitly here because open.rs leaves that txn for the first flush;
/// closing checkpoints the WAL so the bytes match a closed store.
fn ddl_reference(path: &Path) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch("PRAGMA page_size = 16384; PRAGMA journal_mode = WAL;")
        .unwrap();
    let (ddl, _tail) = crate::kernel::store::schema::SCHEMA
        .split_once("\nCOMMIT;\n")
        .unwrap_or((crate::kernel::store::schema::SCHEMA, ""));
    conn.execute_batch(ddl).unwrap();
    conn.execute_batch("COMMIT;").unwrap();
}

fn dump(conn: &rusqlite::Connection, sql: &str) -> Vec<Vec<rusqlite::types::Value>> {
    let mut stmt = conn.prepare(sql).unwrap();
    let cols = stmt.column_count();
    let rows = stmt
        .query_map([], |row| {
            (0..cols)
                .map(|i| row.get::<_, rusqlite::types::Value>(i))
                .collect()
        })
        .unwrap();
    rows.map(|r| r.unwrap()).collect()
}

fn be_u32(header: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([
        header[off],
        header[off + 1],
        header[off + 2],
        header[off + 3],
    ])
}

#[test]
fn fresh_image_matches_ddl_schema() {
    let ref_path = temp_db("ddl_ref");
    let fresh_path = temp_db("image_schema");
    ddl_reference(&ref_path);
    let ref_bytes = std::fs::read(&ref_path).unwrap();
    let image = decode_image(&std::fs::read(IMAGE_PATH).unwrap());
    let fresh = Store::open(&fresh_path).unwrap();
    let fresh_bytes = std::fs::read(&fresh_path).unwrap();
    assert!(
        fresh_bytes == image,
        "file differs: {} vs {} bytes, first diff {:?}",
        fresh_bytes.len(),
        image.len(),
        fresh_bytes.iter().zip(&image).position(|(a, b)| a != b)
    );
    assert_eq!(image.len(), ref_bytes.len(), "file size");
    let h = &image[..100];
    // Raw header: WAL 2/2 proof, page layout, schema/pragma fields.
    assert_eq!(u16::from_be_bytes([h[16], h[17]]), 16384);
    assert_eq!((h[18], h[19], h[20]), (2, 2, 0), "WAL write/read, reserved");
    assert_eq!(&h[21..24], &[64, 32, 32], "payload fractions");
    assert_eq!(be_u32(h, 44), 4, "schema format");
    assert_eq!(be_u32(h, 56), 1, "text encoding");
    assert_eq!(be_u32(h, 60), 2, "user_version");
    assert_eq!(be_u32(h, 64), 0, "incremental vacuum");
    assert_eq!(be_u32(h, 68), 18630, "application_id");
    assert_eq!(be_u32(h, 52), 0, "largest root page / auto_vacuum");
    for (name, off, len) in [
        ("page_size", 16, 2),
        ("write_version", 18, 1),
        ("read_version", 19, 1),
        ("reserved", 20, 1),
        ("max_payload", 21, 1),
        ("min_payload", 22, 1),
        ("leaf_payload", 23, 1),
        ("change_counter", 24, 4),
        ("page_count", 28, 4),
        ("freelist_trunk", 32, 4),
        ("freelist_count", 36, 4),
        ("schema_cookie", 40, 4),
        ("schema_format", 44, 4),
        ("cache_size", 48, 4),
        ("largest_root", 52, 4),
        ("encoding", 56, 4),
        ("user_version", 60, 4),
        ("incremental_vacuum", 64, 4),
        ("application_id", 68, 4),
        ("version_valid_for", 92, 4),
    ] {
        assert_eq!(
            h[off..off + len],
            ref_bytes[off..off + len],
            "header {name}"
        );
    }
    let diffs: Vec<usize> = image
        .iter()
        .zip(&ref_bytes)
        .enumerate()
        .filter(|(i, (a, b))| !SQLITE_VERSION.contains(i) && a != b)
        .map(|(i, _)| i)
        .collect();
    assert!(
        diffs.is_empty(),
        "differing bytes: {} at {:?}",
        diffs.len(),
        &diffs[..diffs.len().min(16)]
    );
    let ref_conn = rusqlite::Connection::open(&ref_path).unwrap();
    let f = fresh.lock_conn();
    // encoding and auto_vacuum pragmas are compiled out (SQLITE_OMIT_UTF16 /
    // SQLITE_OMIT_AUTOVACUUM); their header fields (offsets 56 and 52) are
    // compared above instead.
    for p in [
        "page_count",
        "freelist_count",
        "schema_version",
        "user_version",
        "application_id",
        "max_page_count",
    ] {
        let sql = format!("PRAGMA {p}");
        let a: i64 = f.query_row(&sql, [], |r| r.get(0)).unwrap();
        let b: i64 = ref_conn.query_row(&sql, [], |r| r.get(0)).unwrap();
        assert_eq!(a, b, "PRAGMA {p}");
    }
    let journal = |c: &rusqlite::Connection| -> String {
        c.query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(journal(&f), journal(&ref_conn));
    let master = "SELECT type, name, tbl_name, rootpage, sql FROM sqlite_master ORDER BY rowid";
    assert_eq!(dump(&f, master), dump(&ref_conn, master));
    // A live fresh Store reserves its first id lease block on first flush
    // (counters.event_id 1 -> 4097); the on-disk image seed stays 1 below.
    let live = dump(&f, "SELECT * FROM counters ORDER BY 1");
    assert_eq!(live.len(), 1, "counters rows: {live:?}");
    assert_eq!(live[0][0], rusqlite::types::Value::Text("event_id".into()));
    assert!(matches!(live[0][1], rusqlite::types::Value::Integer(n) if n >= 4097));
    let img_path = temp_db("image_copy");
    std::fs::write(&img_path, &image).unwrap();
    let img_conn = rusqlite::Connection::open(&img_path).unwrap();
    let names: Vec<String> = dump(
        &ref_conn,
        "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name",
    )
    .into_iter()
    .map(|row| match &row[0] {
        rusqlite::types::Value::Text(t) => t.clone(),
        other => panic!("table name not text: {other:?}"),
    })
    .collect();
    assert_eq!(
        names,
        [
            "blobs",
            "counters",
            "events",
            "jobs",
            "mcp_catalog",
            "projects",
            "sessions"
        ]
    );
    for t in &names {
        let sql = format!("SELECT * FROM {t} ORDER BY 1, 2");
        let rows = dump(&img_conn, &sql);
        assert_eq!(rows, dump(&ref_conn, &sql), "rows of {t}");
        if t != "counters" {
            assert!(rows.is_empty(), "unexpected seed rows in {t}: {rows:?}");
        }
    }
    drop(f);
    drop(fresh);
    drop(img_conn);
    drop(ref_conn);
    remove_db(&img_path);
    remove_db(&ref_path);
    remove_db(&fresh_path);
}

/// Regenerates `schema_v2.z` from `SCHEMA`:
/// `cargo test -p oir --lib regenerate_schema_v2_z -- --ignored`
#[test]
#[ignore = "rewrites schema_v2.z in-tree; run manually after SCHEMA edits"]
fn regenerate_schema_v2_z() {
    let path = temp_db("regen");
    ddl_reference(&path);
    let mut bytes = std::fs::read(&path).unwrap();
    remove_db(&path);
    // Keep the committed SQLite version stamp so an unchanged `SCHEMA`
    // regenerates to a byte-identical decoded image on any SQLite build.
    if let Ok(old) = std::fs::read(IMAGE_PATH) {
        let old = decode_image(&old);
        bytes[SQLITE_VERSION.start..SQLITE_VERSION.end]
            .copy_from_slice(&old[SQLITE_VERSION.start..SQLITE_VERSION.end]);
    }
    std::fs::write(IMAGE_PATH, encode_image(&bytes)).unwrap();
}
