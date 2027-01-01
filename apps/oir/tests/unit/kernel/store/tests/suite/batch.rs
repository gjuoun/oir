use super::{remove_db, temp_db};
use crate::kernel::store::{AppendOptions, Event, SessionOptions, Store};
use std::path::{Path, PathBuf};
/// Counts SQLite WAL commit frames: 32B header, then frames of 24B + page_size;
/// a frame whose header offset 4 (db_size) is non-zero commits a transaction.
fn wal_commits(db: &Path) -> usize {
    let wal = PathBuf::from(format!("{}-wal", db.display()));
    let Ok(data) = std::fs::read(&wal) else {
        return 0;
    };
    if data.len() < 32 {
        return 0;
    }
    let page = u32::from_be_bytes([data[8], data[9], data[10], data[11]]) as usize;
    if page == 0 {
        return 0;
    }
    let frame = 24 + page;
    let mut pos = 32;
    let mut commits = 0;
    while pos + frame <= data.len() {
        let db_size =
            u32::from_be_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]]);
        if db_size != 0 {
            commits += 1;
        }
        pos += frame;
    }
    commits
}
fn session(store: &mut Store) -> String {
    store
        .create_session("/tmp/batch", SessionOptions::default())
        .unwrap()
}
fn append_ok(store: &mut Store, sid: &str, kind: &str, payload: &str) -> Event {
    store
        .append(sid, kind, payload, AppendOptions::default())
        .unwrap()
}
#[test]
fn batch_append_coalesces_commits() {
    let path = temp_db("batch_coalesce");
    let mut store = Store::open(&path).unwrap();
    let sid = session(&mut store);
    store.flush().unwrap();
    let before = wal_commits(&path);
    for i in 0..10 {
        append_ok(&mut store, &sid, "user", &format!("{{\"i\":{i}}}"));
    }
    store.flush().unwrap();
    let after = wal_commits(&path);
    assert_eq!(
        after - before,
        1,
        "10 appends + flush must coalesce into 1 WAL commit (before={before} after={after})"
    );
    drop(store);
    remove_db(&path);
}
#[test]
fn read_your_writes_without_flush() {
    let mut store = Store::open(":memory:").unwrap();
    let sid = session(&mut store);
    let e1 = append_ok(&mut store, &sid, "user", "{\"text\":\"one\"}");
    let s = store.get_session(&sid).unwrap().unwrap();
    assert_eq!(s.head, Some(e1.id));
    assert_eq!(s.n_events, 1);
    assert_eq!(store.head_path(&sid).unwrap(), vec![e1.clone()]);
    assert_eq!(store.path(e1.id).unwrap(), vec![e1.clone()]);
    assert_eq!(store.list_sessions(10).unwrap()[0].n_events, 1);
    assert_eq!(store.list_sessions(10).unwrap()[0].head, Some(e1.id));
    let e2 = append_ok(&mut store, &sid, "assistant", "{\"text\":\"two\"}");
    let hp = store.head_path(&sid).unwrap();
    assert_eq!(hp.len(), 2);
    assert_eq!(hp[1].id, e2.id);
    let s = store.get_session(&sid).unwrap().unwrap();
    assert_eq!(s.head, Some(e2.id));
    assert_eq!(s.n_events, 2);
    let mut store = Store::open(":memory:").unwrap();
    let sid = session(&mut store);
    let mut ids = Vec::new();
    for i in 0..20 {
        let e = append_ok(&mut store, &sid, "user", &format!("{{\"n\":{i}}}"));
        ids.push(e.id);
    }
    store.flush().unwrap();
    let path = store.head_path(&sid).unwrap();
    assert_eq!(path.len(), 20);
    for (i, ev) in path.iter().enumerate() {
        assert_eq!(ev.id, ids[i]);
        assert_eq!(ev.parent_id, if i == 0 { None } else { Some(ids[i - 1]) });
        assert_eq!(ev.session_id, sid);
    }
    let s = store.get_session(&sid).unwrap().unwrap();
    assert_eq!(s.head, Some(ids[19]));
    assert_eq!(s.n_events, 20);
    assert_eq!(store.path(ids[19]).unwrap(), path);
    let mut a = Store::open(":memory:").unwrap();
    let b = Store::open(":memory:").unwrap();
    let sid = session(&mut a);
    for i in 0..5 {
        append_ok(&mut a, &sid, "user", &format!("{{\"m\":{i}}}"));
    }
    assert_eq!(a.get_session(&sid).unwrap().unwrap().n_events, 5);
    assert_eq!(a.head_path(&sid).unwrap().len(), 5);
    a.flush().unwrap();
    assert_eq!(a.head_path(&sid).unwrap().len(), 5);
    assert_eq!(b.list_sessions(10).unwrap().len(), 0);
    assert!(b.get_session(&sid).unwrap().is_none());
    assert_eq!(b.head_path(&sid).unwrap(), vec![]);
}
#[test]
fn concurrent_sessions_keep_order() {
    let path = temp_db("batch_concurrent");
    let mut store = Store::open(&path).unwrap();
    let s1 = session(&mut store);
    let s2 = session(&mut store);
    let (mut h1, mut h2) = (store.clone(), store.clone());
    let (t1_sid, t2_sid) = (s1.clone(), s2.clone());
    let t1 = std::thread::spawn(move || {
        for i in 0..10 {
            append_ok(&mut h1, &t1_sid, "user", &format!("{{\"a\":{i}}}"));
        }
    });
    let t2 = std::thread::spawn(move || {
        for i in 0..10 {
            append_ok(&mut h2, &t2_sid, "assistant", &format!("{{\"b\":{i}}}"));
        }
    });
    t1.join().unwrap();
    t2.join().unwrap();
    store.flush().unwrap();
    for (sid, kind) in [(&s1, "user"), (&s2, "assistant")] {
        let path = store.head_path(sid).unwrap();
        assert_eq!(path.len(), 10, "session {sid} chain length");
        for (i, ev) in path.iter().enumerate() {
            assert_eq!(ev.session_id, *sid);
            assert_eq!(ev.kind, kind);
            let __a = &ev.parent_id;
            let __b = &if i == 0 { None } else { Some(path[i - 1].id) };
            assert_eq!(__a, __b);
        }
        let __a = &store.get_session(sid).unwrap().unwrap().head;
        let __b = &Some(path[9].id);
        assert_eq!(__a, __b);
    }
    drop(store);
    remove_db(&path);
}
#[test]
fn set_head_flushes_then_redirects() {
    let path = temp_db("batch_set_head");
    let mut store = Store::open(&path).unwrap();
    let sid = session(&mut store);
    let e1 = append_ok(&mut store, &sid, "user", "{\"n\":1}");
    let e2 = append_ok(&mut store, &sid, "assistant", "{\"n\":2}");
    store.set_head(&sid, Some(e1.id)).unwrap();
    let e3 = append_ok(&mut store, &sid, "assistant", "{\"n\":3}");
    assert_eq!(e3.parent_id, Some(e1.id));
    let hp = store.head_path(&sid).unwrap();
    let __a = hp.iter().map(|e| e.id).collect::<Vec<_>>();
    assert_eq!(__a, vec![e1.id, e3.id]);
    assert_eq!(store.get_session(&sid).unwrap().unwrap().head, Some(e3.id));
    store.flush().unwrap();
    drop(store);
    let mut reopened = Store::open(&path).unwrap();
    let open_hp = reopened.head_path(&sid).unwrap();
    let __a = open_hp.iter().map(|e| e.id).collect::<Vec<_>>();
    assert_eq!(__a, vec![e1.id, e3.id]);
    assert_eq!(reopened.path(e2.id).unwrap().len(), 2);
    assert_eq!(reopened.get_session(&sid).unwrap().unwrap().n_events, 3);
    reopened.flush().unwrap();
    drop(reopened);
    remove_db(&path);
    let path = temp_db("batch_drop_flush");
    let (sid, e1, e2) = {
        let mut store = Store::open(&path).unwrap();
        let sid = session(&mut store);
        let e1 = append_ok(&mut store, &sid, "user", "{\"n\":1}");
        let e2 = append_ok(&mut store, &sid, "assistant", "{\"n\":2}");
        (sid, e1, e2)
    };
    let store = Store::open(&path).unwrap();
    let s = store.get_session(&sid).unwrap().unwrap();
    assert_eq!(s.head, Some(e2.id));
    assert_eq!(s.n_events, 2);
    let p = store.path(e2.id).unwrap();
    let __a = p.iter().map(|e| e.id).collect::<Vec<_>>();
    assert_eq!(__a, vec![e1.id, e2.id]);
    drop(store);
    remove_db(&path);
}
