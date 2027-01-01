use super::{named, parented, suite_append_ok as append_ok};
use crate::kernel::store::{SessionOptions, Store, StoreError};
#[test]
fn store_sessions_create_get_list_title() {
    let mut store = Store::open(":memory:").unwrap();
    let __c1 = store.create_session("/tmp/a", SessionOptions::default());
    let s1 = __c1.unwrap();
    let __c2 = store.create_session("/tmp/a", SessionOptions::default());
    let s2 = __c2.unwrap();
    assert!(s1.starts_with("s_"));
    assert_eq!(s1.len(), 8);
    assert!(
        s1[2..]
            .chars()
            .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
    );
    assert_ne!(s1, s2);
    let child = parented(&mut store, "/tmp/a", &s1);
    let sub = store.get_session(&child).unwrap().unwrap();
    assert_eq!(sub.parent_session, s1);
    let got = store.get_session(&s1).unwrap().unwrap();
    assert_eq!(got.id, s1);
    assert_eq!(got.cwd, "/tmp/a");
    assert_eq!(got.n_events, 0);
    assert_eq!(got.head, None);
    assert_eq!(got.title, "");
    // Prefix lookup (long enough to be unambiguous).
    let by_prefix = store.get_session(&s1[..s1.len() - 1]).unwrap().unwrap();
    assert_eq!(by_prefix.id, s1);
    assert!(store.get_session("").unwrap().is_none());
    assert!(store.get_session("no_such").unwrap().is_none());
    // list_sessions omits sub-sessions and orders newest created first.
    let listed = store.list_sessions(10).unwrap();
    let ids: Vec<&str> = listed.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, vec![s2.as_str(), s1.as_str()]);
    assert!(store.set_title(&s1, "first prompt").unwrap());
    assert!(!store.set_title(&s1, "second prompt").unwrap());
    let __a = &store.get_session(&s1).unwrap().unwrap().title;
    let __b = &"first prompt";
    assert_eq!(__a, __b);
    // Explicit id is kept as-is.
    let opts = SessionOptions {
        id: Some("s_imported".into()),
        title: "Imported".into(),
        ..Default::default()
    };
    let imported = store.create_session("/tmp/b", opts).unwrap();
    assert_eq!(imported, "s_imported");
    let got = store.get_session("s_imported").unwrap().unwrap();
    assert_eq!(got.title, "Imported");
    assert_eq!(got.cwd, "/tmp/b");
    let mut store = Store::open(":memory:").unwrap();
    let older = named(&mut store, "/tmp/a", "s_older");
    let newer = named(&mut store, "/tmp/a", "s_newer");
    let _child = parented(&mut store, "/tmp/a", &newer);
    let _other = named(&mut store, "/tmp/b", "s_other");
    // A newer type: oir peer session (agent peer:<name>) must not
    // become the directory's latest session for -c.
    let opts = SessionOptions {
        id: Some("s_peer0".into()),
        agent: "peer:deep".into(),
        ..Default::default()
    };
    let _peer = store.create_session("/tmp/a", opts).unwrap();
    let latest_a = store.latest_session_for_cwd("/tmp/a").unwrap().unwrap().id;
    assert_eq!(latest_a, newer);
    let latest_b = store.latest_session_for_cwd("/tmp/b").unwrap().unwrap().id;
    assert_eq!(latest_b, "s_other");
    assert!(store.latest_session_for_cwd("/tmp/none").unwrap().is_none());
    assert_ne!(older, newer);
    let conn = store.lock_conn();
    let mut stmt = conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT id FROM sessions \
             WHERE parent_session IS NULL
    AND cwd = ?1 \
             AND COALESCE(agent, '') NOT LIKE 'peer:%' \
             ORDER BY created_ns
    DESC, id DESC LIMIT 1",
        )
        .unwrap();
    let __c3 = stmt.query_map(["/tmp/a"], |row| row.get::<_, String>(3));
    let __g0 = __c3.unwrap();
    let details: Vec<String> = __g0.map(|row| row.unwrap()).collect();
    assert!(
        details
            .iter()
            .any(|d| d.contains("idx_sessions_cwd_created")),
        "plan: {details:?}"
    );
    let mut store = Store::open(":memory:").unwrap();
    let id = |id: &str| SessionOptions {
        id: Some(id.into()),
        ..Default::default()
    };
    let sid = store.create_session("/tmp/batch", id("s_alpha1")).unwrap();
    let other = store.create_session("/tmp/batch", id("s_beta01")).unwrap();
    let e1 = append_ok(&mut store, &sid, 1);
    let e2 = append_ok(&mut store, &sid, 2);
    let foreign = append_ok(&mut store, &other, 9);
    let prefix = "s_al";
    assert_eq!(store.head_path(&sid).unwrap().len(), 2);
    store.set_head(prefix, Some(e1.id)).unwrap();
    let s = store.get_session(&sid).unwrap().unwrap();
    assert_eq!(s.head, Some(e1.id));
    assert_eq!(s.head_seq, e1.seq);
    let hp = store.head_path(prefix).unwrap();
    assert_eq!(hp.iter().map(|e| e.id).collect::<Vec<_>>(), vec![e1.id]);
    assert_eq!(store.path(e2.id).unwrap().len(), 2, "old branch untouched");
    store.set_head(prefix, None).unwrap();
    let s = store.get_session(&sid).unwrap().unwrap();
    assert_eq!(s.head, None);
    assert_eq!(s.head_seq, 0);
    assert_eq!(store.head_path(&sid).unwrap().len(), 0);
    let root = append_ok(&mut store, &sid, 3);
    assert_eq!(root.parent_id, None);
    assert_eq!(root.depth, 0);
    assert!(matches!(
        store.set_head("s_nope", None),
        Err(StoreError::NotFound)
    ));
    assert!(matches!(
        store.set_head("s_nope", Some(e1.id)),
        Err(StoreError::NotFound)
    ));
    assert!(matches!(
        store.set_head(prefix, Some(foreign.id)),
        Err(StoreError::NotInSession)
    ));
}
#[test]
fn store_session_ids_stay_unique() {
    let mut store = Store::open(":memory:").unwrap();
    let ids: std::collections::HashSet<String> = (0..500)
        .map(|_| {
            store
                .create_session("/tmp/u", SessionOptions::default())
                .unwrap()
        })
        .collect();
    assert_eq!(ids.len(), 500);
    let mut store = Store::open(":memory:").unwrap();
    for id in ["s_pref_a", "s_pref_b"] {
        named(&mut store, "/tmp/p", id);
    }
    let __a = &store.get_session("s_pref_").unwrap().unwrap().id;
    let __b = &"s_pref_b";
    assert_eq!(__a, __b);
}
#[test]
fn store_session_name_roundtrip() {
    let mut store = Store::open(":memory:").unwrap();
    let opts = SessionOptions {
        name: "w1-qa".to_owned(),
        ..Default::default()
    };
    let named_id = store.create_session("/tmp/a", opts).unwrap();
    assert_eq!(store.get_session(&named_id).unwrap().unwrap().name, "w1-qa");
    let __c4 = store.create_session("/tmp/a", SessionOptions::default());
    let plain = __c4.unwrap();
    assert_eq!(store.get_session(&plain).unwrap().unwrap().name, "");
    drop(store);
    let mut store = Store::open(":memory:").unwrap();
    let opts = SessionOptions {
        model: "m/one".into(),
        effort: "high".into(),
        ..Default::default()
    };
    let sid = store.create_session("/tmp/a", opts).unwrap();
    let got = store.get_session(&sid).unwrap().unwrap();
    assert_eq!(got.model, "m/one");
    assert_eq!(got.effort, "high");
    store.set_run_config(&sid, "m/two", "").unwrap();
    let got = store.get_session(&sid).unwrap().unwrap();
    assert_eq!(got.model, "m/two");
    assert_eq!(got.effort, "high", "empty never overwrites");
    store.set_run_config(&sid, "", "low").unwrap();
    let got = store.get_session(&sid).unwrap().unwrap();
    assert_eq!(got.model, "m/two");
    assert_eq!(got.effort, "low");
    drop(store);
    let mut store = Store::open(":memory:").unwrap();
    // Default profile on a fresh root session.
    let root = store
        .create_session("/tmp/a", SessionOptions::default())
        .unwrap();
    let profile = store.get_session(&root).unwrap().unwrap().profile;
    assert_eq!(profile, "default");
    // A launch under a named profile stamps it (oir- prefix stripped).
    store.set_profile(&root, "oir-relay").unwrap();
    let profile = store.get_session(&root).unwrap().unwrap().profile;
    assert_eq!(profile, "relay");
    // Child sessions inherit the parent's recorded profile.
    let child = parented(&mut store, "/tmp/a", &root);
    let profile = store.get_session(&child).unwrap().unwrap().profile;
    assert_eq!(profile, "relay");
    // Grandchild inherits through the child as well.
    let grandchild = parented(&mut store, "/tmp/a", &child);
    let profile = store.get_session(&grandchild).unwrap().unwrap().profile;
    assert_eq!(profile, "relay");
    drop(store);
}
