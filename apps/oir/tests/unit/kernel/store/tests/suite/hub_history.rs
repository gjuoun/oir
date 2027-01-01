use super::{suite_child as child, suite_root as root, suite_status as status};
use crate::kernel::store::{AppendOptions, Event, HUB_CAPACITY, HubReceiver, HubRecvError, Store};
fn drain(rx: &mut HubReceiver) -> Vec<Event> {
    let mut out = Vec::new();
    loop {
        match rx.try_recv() {
            Ok(ev) => out.push(ev),
            Err(HubRecvError::Empty) => return out,
            Err(e) => panic!("unexpected hub recv error: {e:?}"),
        }
    }
}
fn plain() -> AppendOptions {
    AppendOptions::default()
}
#[test]
fn hub_broadcasts_run_and_detached_events_to_every_subscriber() {
    let mut store = Store::open(":memory:").unwrap();
    let sid = root(&mut store).expect("root session");
    let mut rx1 = store.subscribe();
    let mut rx2 = store.hub().subscribe();
    assert_eq!(store.hub().subscriber_count(), 2);
    // Run (turn loop) appends.
    store.append(&sid, "user", "{}", plain()).unwrap();
    store.append(&sid, "assistant", "{}", plain()).unwrap();
    // Detached subagent: spawn in the root, events in the child.
    let spawn = store
        .append(&sid, "agent_spawn", "{}", status("running"))
        .unwrap();
    let kid = child(&mut store, &sid, spawn.id, "worker", "w1").expect("child session");
    store.append(&kid, "user", "{}", plain()).unwrap();
    store.append(&kid, "assistant", "{}", plain()).unwrap();
    // Detached peer: spawn recorded in the child, events in grandchild.
    let pspawn = store
        .append(&kid, "peer_spawn", "{}", status("running"))
        .unwrap();
    let gkid = child(&mut store, &kid, pspawn.id, "peer:agy", "agy1").expect("child session");
    store.append(&gkid, "context", "{}", plain()).unwrap();
    // Detached background bash completion injection.
    store
        .append(&sid, "bash_job", "{}", status("done"))
        .unwrap();
    store.flush().unwrap();
    let got1 = drain(&mut rx1);
    let got2 = drain(&mut rx2);
    assert_eq!(got1, got2, "every subscriber gets the same stream");
    let kinds: Vec<&str> = got1.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "user",
            "assistant",
            "agent_spawn",
            "user",
            "assistant",
            "peer_spawn",
            "context",
            "bash_job"
        ]
    );
    assert_eq!(got1[2].session_id, sid);
    assert_eq!(got1[3].session_id, kid);
    assert_eq!(got1[6].session_id, gkid);
    // Received implies durable at the flush publish point.
    let __a = store.events_after_seq(&sid, 0, 100).unwrap().len();
    assert_eq!(__a, 4, "root events re-readable by seq after receipt");
    let mut store = Store::open(":memory:").unwrap();
    let sid = root(&mut store).expect("root session");
    // No subscribers at all: appends/flushes succeed.
    store.append(&sid, "user", "{}", plain()).unwrap();
    store.flush().unwrap();
    let mut dropped = store.subscribe();
    drop(dropped);
    dropped = store.subscribe();
    drop(dropped);
    store.append(&sid, "assistant", "{}", plain()).unwrap();
    store.flush().unwrap();
    assert_eq!(store.hub().subscriber_count(), 0);
    // A Store clone publishes to the original's subscribers.
    let mut rx = store.subscribe();
    let mut clone = store.clone();
    clone.append(&sid, "context", "{}", plain()).unwrap();
    clone.flush().unwrap();
    let got = drain(&mut rx);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].kind, "context");
    let mut store = Store::open(":memory:").unwrap();
    let sid = root(&mut store).expect("root session");
    let mut rx = store.subscribe();
    let total = HUB_CAPACITY + 10;
    for _ in 0..total {
        store.append(&sid, "context", "{}", plain()).unwrap();
    }
    store.flush().unwrap();
    match rx.try_recv() {
        Err(HubRecvError::Lagged(n)) => assert!(n >= 10, "lagged by {n}"),
        other => panic!("expected Lagged, got {other:?}"),
    }
    // The gap is recoverable from the store by seq cursor.
    let mut stream = store.subscribe_since(&sid, 0).unwrap();
    let mut seqs = Vec::new();
    while let Some(ev) = stream.try_next().unwrap() {
        seqs.push(ev.seq);
    }
    assert_eq!(seqs.len(), total);
    assert_eq!(seqs.first(), Some(&1));
    let last = i64::try_from(total).unwrap();
    assert_eq!(seqs.last(), Some(&last));
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "contiguous seqs");
    let mut store = Store::open(":memory:").unwrap();
    let sid = root(&mut store).expect("root session");
    let other = root(&mut store).expect("root session");
    let e1 = store.append(&sid, "user", "{}", plain()).unwrap();
    store.flush().unwrap();
    // e2 sits in the pending overlay when the stream opens: it is
    // backfill now and a live publish at the next flush — once only.
    let e2 = store.append(&sid, "assistant", "{}", plain()).unwrap();
    let mut stream = store.subscribe_since(&sid, e1.seq).unwrap();
    let e3 = store.append(&sid, "tool_result", "{}", plain()).unwrap();
    store.append(&other, "user", "{}", plain()).unwrap();
    let e4 = store.append(&sid, "assistant", "{}", plain()).unwrap();
    store.flush().unwrap();
    let e5 = store.append(&sid, "context", "{}", plain()).unwrap();
    store.flush().unwrap();
    let mut seqs = Vec::new();
    let mut kinds = Vec::new();
    while let Some(ev) = stream.try_next().unwrap() {
        assert_eq!(ev.session_id, sid, "other sessions filtered out");
        seqs.push(ev.seq);
        kinds.push(ev.kind.clone());
    }
    assert_eq!(seqs, vec![e2.seq, e3.seq, e4.seq, e5.seq]);
    assert_eq!(kinds, ["assistant", "tool_result", "assistant", "context"]);
    assert_eq!(stream.cursor(), (sid.clone(), e5.seq));
    // Resuming from a mid cursor yields strictly later events.
    let mut again = store.subscribe_since(&sid, e3.seq).unwrap();
    let mut rest = Vec::new();
    while let Some(ev) = again.try_next().unwrap() {
        rest.push(ev.seq);
    }
    assert_eq!(rest, vec![e4.seq, e5.seq]);
    let mut store = Store::open(":memory:").unwrap();
    let sid = root(&mut store).expect("root session");
    let e1 = store.append(&sid, "user", "{}", plain()).unwrap();
    let e2 = store.append(&sid, "assistant", "{}", plain()).unwrap();
    let e3 = store.append(&sid, "context", "{}", plain()).unwrap();
    store.flush().unwrap();
    let mut stream = store.subscribe_since(&sid, e1.seq).unwrap();
    let __m = "undelivered backfill must not advance the cursor";
    assert_eq!(stream.cursor(), (sid.clone(), e1.seq), "{__m}");
    assert_eq!(stream.seen_seq(), e1.seq);
    let ev = stream.try_next().unwrap().unwrap();
    assert_eq!(ev.seq, e2.seq);
    assert_eq!(stream.cursor(), (sid.clone(), e2.seq));
    let ev = stream.try_next().unwrap().unwrap();
    assert_eq!(ev.seq, e3.seq);
    assert_eq!(stream.cursor(), (sid.clone(), e3.seq));
    assert!(stream.try_next().unwrap().is_none());
    // Refill after a hub lag continues from the delivered cursor
    // with no duplicate and no gap.
    let total = HUB_CAPACITY + 5;
    for _ in 0..total {
        store.append(&sid, "context", "{}", plain()).unwrap();
    }
    store.flush().unwrap();
    let mut seqs = Vec::new();
    while let Some(ev) = stream.try_next().unwrap() {
        seqs.push(ev.seq);
    }
    let last = e3.seq + i64::try_from(total).unwrap();
    assert_eq!(seqs, ((e3.seq + 1)..=last).collect::<Vec<_>>());
    assert_eq!(stream.cursor(), (sid, last));
}
