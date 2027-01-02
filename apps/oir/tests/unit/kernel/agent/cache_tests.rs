use super::tests::{a, a_stop, ev, report_ev, tr, u};
use super::*;
fn with_id(mut e: Event, id: i64, parent: Option<i64>) -> Event {
    e.id = id;
    e.parent_id = parent;
    e
}
fn idu(id: i64, parent: Option<i64>, text: &str) -> Event {
    with_id(u(text), id, parent)
}
fn ida(id: i64, parent: Option<i64>, blocks: &Value) -> Event {
    with_id(a(blocks), id, parent)
}
fn idtr(id: i64, parent: Option<i64>, tid: &str, content: &str, err: bool) -> Event {
    with_id(tr(tid, "read", content, err), id, parent)
}
fn idstop(id: i64, parent: Option<i64>, blocks: &Value, stop: &str) -> Event {
    with_id(a_stop(blocks, stop), id, parent)
}
fn cache_path() -> Vec<Event> {
    let tool_use = json!([{"type": "tool_use", "id": "t1", "name": "read", "input": {}}]);
    let refused = json!([{"type": "text", "text": "refused"}]);
    let fin = json!([{"type": "text", "text": "final"}]);
    let steer = ev(kind::STEER, &json!({"text": "steer note"}).to_string());
    vec![
        idu(1, None, "go"),
        ida(2, Some(1), &tool_use),
        idtr(3, Some(2), "t1", "body", false),
        with_id(steer, 4, Some(3)),
        with_id(report_ev("BG", ""), 5, Some(4)),
        idstop(6, Some(5), &refused, "refusal"),
        idstop(7, Some(6), &fin, "end_turn"),
    ]
}
#[test]
fn cache_matches_full_on_every_prefix() {
    // Includes the pending-flush boundary: prefix ending at e1 flushes t1
    // synthetically in the snapshot, and e2 must still resolve it after.
    let events = cache_path();
    let mut cache = MessageCache::new();
    for end in 1..=events.len() {
        let __a = cache.build(&events[..end]);
        assert_eq!(__a, build_messages(&events[..end]), "prefix {end}");
    }
    let events = cache_path();
    let mut cache = MessageCache::new();
    let _ = cache.build(&events);
    // Rewind: shorter path.
    assert_eq!(cache.build(&events[..2]), build_messages(&events[..2]));
    // Branch from the rewound head with different events.
    let mut branch = events[..2].to_vec();
    branch.push(with_id(tr("t1", "read", "other", true), 8, Some(2)));
    branch.push(with_id(
        a_stop(&json!([{"type": "text", "text": "branched"}]), "end_turn"),
        9,
        Some(8),
    ));
    assert_eq!(cache.build(&branch), build_messages(&branch));
    let events = cache_path();
    let mut cache = MessageCache::new();
    let _ = cache.build(&events[..4]);
    // Same length, different tail payload/id: boundary id differs.
    let mut other = events[..3].to_vec();
    other.push(with_id(
        ev(kind::STEER, &json!({"text": "different"}).to_string()),
        10,
        Some(3),
    ));
    assert_eq!(cache.build(&other), build_messages(&other));
    // Orphaned result: tool_use rewound away, only the result remains.
    let orphan = vec![events[0].clone(), events[2].clone()];
    assert_eq!(cache.build(&orphan), build_messages(&orphan));
    let msgs = cache.build(&orphan);
    assert!(!msgs.to_string().contains("body"), "{msgs}");
    let events = cache_path();
    let mut cache = MessageCache::new();
    let _ = cache.build(&events);
    // Compaction rewrite: a new root event replaces the old first event;
    // later ids coincide but the first id differs, so the cache rebuilds.
    let mut rewritten = events.clone();
    rewritten[0] = with_id(u("summary"), 99, None);
    assert_eq!(cache.build(&rewritten), build_messages(&rewritten));
    // Test-fixture events carry empty ids: fingerprint fallback must catch
    // a same-length payload change.
    let a_events = vec![u("one"), a(&json!([{"type": "text", "text": "a"}]))];
    let b_events = vec![u("two"), a(&json!([{"type": "text", "text": "a"}]))];
    let mut cache = MessageCache::new();
    assert_eq!(cache.build(&a_events), build_messages(&a_events));
    assert_eq!(cache.build(&b_events), build_messages(&b_events));
}
fn bench_events(n: usize) -> Vec<Event> {
    let mut events: Vec<Event> = (0..).flat_map(|i| {vec![u(&format!("question {i}")),
    a(&json!([{"type": "text", "text": format!("checking {i}")}, {"type": "tool_use", "id":
    format!("t{i}"), "name": "read", "input": {"path": format!("a{i}.txt")}}])),
    tr(&format!("t{i}"), "read", &format!("file body {i} with some text to parse and clone"),
    false), a_stop(&json!([{"type": "text", "text": format!("done {i}")}]), "tool_calls"),]})
    .take(n).collect();
    // Production-shaped identity: unique ids along a parent chain.
    for (idx, event) in events.iter_mut().enumerate() {
        event.id = i64::try_from(idx + 1).unwrap_or(0);
        event.parent_id = (idx > 0).then(|| i64::try_from(idx).unwrap_or(0));
    }
    events
}
/// Baseline probe (W-3 Step 1): prints build_messages cost vs history size.
/// Ignored by default; run with --release -- --ignored --nocapture.
#[test]
fn cache_matches_full_with_retain_ctx() {
    let tmp = crate::kernel::mcp::tests::fixtures::TempDir::new("retain-cache");
    let ctx = crate::kernel::retain::RetainCtx {
        data_dir: Some(tmp.path().to_path_buf()),
        session: Some("sess-c".to_owned()),
    };
    let big = format!("HEAD-MARKER\n{}\nTAIL-MARKER", "x".repeat(8000));
    let tool_use = json!([{"type": "tool_use", "id": "t1", "name": "read", "input": {}}]);
    let mut events = vec![
        idu(1, None, "go"),
        ida(2, Some(1), &tool_use),
        idtr(3, Some(2), "t1", &big, false),
        idstop(
            6,
            Some(3),
            &json!([{"type": "text", "text": "done"}]),
            "end_turn",
        ),
    ];
    let mut plain = MessageCache::new();
    for end in 1..=events.len() {
        let __a = plain.build(&events[..end]);
        assert_eq!(__a, build_messages(&events[..end]), "plain prefix {end}");
    }
    let mut cached = MessageCache::new();
    for end in 1..=events.len() {
        let __a = cached.build_with(&events[..end], Some(&ctx));
        let __b = build_messages_with(&events[..end], Some(&ctx));
        assert_eq!(__a, __b, "ctx prefix {end}");
    }
    let before = cached.build_with(&events, Some(&ctx));
    let text = before.to_string();
    assert!(text.contains("HEAD-MARKER") && text.contains("TAIL-MARKER"));
    assert!(text.contains("The full output is saved at "));
    assert!(text.contains("retained-read-3.txt"));
    assert!(!text.contains(&"x".repeat(5000)), "middle elided");
    events.push(idu(7, Some(6), "again"));
    let after = cached.build_with(&events, Some(&ctx));
    let arr_before = before.as_array().expect("messages");
    let arr_after = after.as_array().expect("messages");
    assert_eq!(
        &arr_after[..arr_before.len()],
        arr_before.as_slice(),
        "earlier projected text stays byte-identical"
    );
    let fresh = MessageCache::new().build_with(&events, Some(&ctx));
    assert_eq!(fresh, after, "rebuild is deterministic");
}
#[test]
fn cache_resets_when_retain_ctx_switches() {
    let tmp = crate::kernel::mcp::tests::fixtures::TempDir::new("retain-switch");
    let ctx = crate::kernel::retain::RetainCtx {
        data_dir: Some(tmp.path().to_path_buf()),
        session: Some("sess-sw".to_owned()),
    };
    let big = format!("HEAD-MARKER\n{}\nTAIL-MARKER", "y".repeat(8000));
    let tool_use = json!([{"type": "tool_use", "id": "t1", "name": "read", "input": {}}]);
    let events = vec![
        idu(1, None, "go"),
        ida(2, Some(1), &tool_use),
        idtr(3, Some(2), "t1", &big, false),
        idstop(
            6,
            Some(3),
            &json!([{"type": "text", "text": "done"}]),
            "end_turn",
        ),
    ];
    let mut cache = MessageCache::new();
    let with_ctx = cache.build_with(&events, Some(&ctx));
    assert_eq!(with_ctx, build_messages_with(&events, Some(&ctx)));
    assert!(
        with_ctx
            .to_string()
            .contains("The full output is saved at ")
    );
    let plain = cache.build(&events);
    assert_eq!(plain, build_messages(&events), "ctx -> None resets");
    let text = plain.to_string();
    assert!(
        !text.contains("The full output is saved at "),
        "no stale projected text"
    );
    assert!(text.contains("HEAD-MARKER") && text.contains("TAIL-MARKER"));
    let again = cache.build_with(&events, Some(&ctx));
    assert_eq!(
        again,
        build_messages_with(&events, Some(&ctx)),
        "None -> ctx resets"
    );
    assert_eq!(again, with_ctx);
}

#[test]
#[ignore = "perf probe"]
fn bench_build_messages_cost() {
    use std::time::Instant;
    fn timed(name: &str, mut f: impl FnMut() -> usize) {
        let start = Instant::now();
        let acc = f();
        let elapsed = start.elapsed().as_secs_f64() * 1e3;
        println!("{name} elapsed_ms={elapsed:.3} acc={acc}");
    }
    for n in [100usize, 500, 1000] {
        let events = bench_events(n);
        let reps = 200;
        let mut total_len = 0usize;
        let msgs = build_messages(&events).as_array().map_or(0, Vec::len);
        let name = format!("build_messages n={n} msgs={msgs} reps={reps}");
        timed(&name, || {
            for _ in 0..reps {
                total_len += build_messages(&events).as_array().map_or(0, Vec::len);
            }
            total_len / reps
        });
    }
    // Cumulative agent-loop shapes: rebuild every prefix 1..=500, full vs incremental.
    let events = bench_events(500);
    let mut cache = MessageCache::new();
    for (name, use_cache) in [
        ("cumulative full rebuild prefixes 1..=500", false),
        ("cumulative incremental prefixes 1..=500", true),
    ] {
        timed(name, || {
            (1..=events.len())
                .map(|end| {
                    let msgs = if use_cache {
                        cache.build(&events[..end])
                    } else {
                        build_messages(&events[..end])
                    };
                    msgs.as_array().map_or(0, Vec::len)
                })
                .sum()
        });
    }
    assert_eq!(cache.build(&events), build_messages(&events));
}
