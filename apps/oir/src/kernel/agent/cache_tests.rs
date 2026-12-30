use super::tests::ev;
use super::*;

fn id_ev(id: i64, parent: Option<i64>, ev_kind: &str, payload: &str) -> Event {
    let mut e = ev(ev_kind, payload);
    e.id = id;
    e.parent_id = parent;
    e
}

fn cache_path() -> Vec<Event> {
    vec![
        id_ev(1, None, kind::USER, r#"{"text":"go"}"#),
        id_ev(
            2,
            Some(1),
            kind::ASSISTANT,
            r#"{"content":[{"type":"tool_use","id":"t1","name":"read","input":{}}]}"#,
        ),
        id_ev(
            3,
            Some(2),
            kind::TOOL_RESULT,
            r#"{"tool_use_id":"t1","content":"body","is_error":false}"#,
        ),
        id_ev(4, Some(3), kind::STEER, r#"{"text":"steer note"}"#),
        id_ev(
            5,
            Some(4),
            "agent_report",
            r#"{"job_id":"s_child","preset":"worker","status":"stop","report":"BG","footer":"","path":""}"#,
        ),
        id_ev(
            6,
            Some(5),
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"refused"}],"stop_reason":"refusal"}"#,
        ),
        id_ev(
            7,
            Some(6),
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"final"}],"stop_reason":"end_turn"}"#,
        ),
    ]
}

#[test]
fn cache_matches_full_on_every_prefix() {
    // Includes the pending-flush boundary: prefix ending at e1 flushes t1
    // synthetically in the snapshot, and e2 must still resolve it after.
    let events = cache_path();
    let mut cache = MessageCache::new();
    for end in 1..=events.len() {
        assert_eq!(
            cache.build(&events[..end]),
            build_messages(&events[..end]),
            "prefix {end}"
        );
    }
}

#[test]
fn cache_rewind_then_branch_rebuilds() {
    let events = cache_path();
    let mut cache = MessageCache::new();
    let _ = cache.build(&events);
    // Rewind: shorter path.
    assert_eq!(cache.build(&events[..2]), build_messages(&events[..2]));
    // Branch from the rewound head with different events.
    let branch = vec![
        events[0].clone(),
        events[1].clone(),
        id_ev(
            8,
            Some(2),
            kind::TOOL_RESULT,
            r#"{"tool_use_id":"t1","content":"other","is_error":true}"#,
        ),
        id_ev(
            9,
            Some(8),
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"branched"}],"stop_reason":"end_turn"}"#,
        ),
    ];
    assert_eq!(cache.build(&branch), build_messages(&branch));
}

#[test]
fn cache_branch_same_length_and_orphan_result() {
    let events = cache_path();
    let mut cache = MessageCache::new();
    let _ = cache.build(&events[..4]);
    // Same length, different tail payload/id: boundary id differs.
    let other = vec![
        events[0].clone(),
        events[1].clone(),
        events[2].clone(),
        id_ev(10, Some(3), kind::STEER, r#"{"text":"different"}"#),
    ];
    assert_eq!(cache.build(&other), build_messages(&other));
    // Orphaned result: tool_use rewound away, only the result remains.
    let orphan = vec![events[0].clone(), events[2].clone()];
    assert_eq!(cache.build(&orphan), build_messages(&orphan));
    let msgs = cache.build(&orphan);
    assert!(!msgs.to_string().contains("body"), "{msgs}");
}

#[test]
fn cache_compaction_rewrite_and_first_id_guard() {
    let events = cache_path();
    let mut cache = MessageCache::new();
    let _ = cache.build(&events);
    // Compaction rewrite: a new root event replaces the old first event;
    // later ids coincide but the first id differs, so the cache rebuilds.
    let mut rewritten = events.clone();
    rewritten[0] = id_ev(99, None, kind::USER, r#"{"text":"summary"}"#);
    assert_eq!(cache.build(&rewritten), build_messages(&rewritten));
}

#[test]
fn cache_empty_id_fallback_rebuilds_on_payload_change() {
    // Test-fixture events carry empty ids: fingerprint fallback must catch
    // a same-length payload change.
    let a = vec![
        ev(kind::USER, r#"{"text":"one"}"#),
        ev(
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"a"}]}"#,
        ),
    ];
    let b = vec![
        ev(kind::USER, r#"{"text":"two"}"#),
        ev(
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"a"}]}"#,
        ),
    ];
    let mut cache = MessageCache::new();
    assert_eq!(cache.build(&a), build_messages(&a));
    assert_eq!(cache.build(&b), build_messages(&b));
}

fn bench_events(n: usize) -> Vec<Event> {
    let mut events = Vec::with_capacity(n);
    let mut i = 0;
    while events.len() < n {
        events.push(ev(kind::USER, &format!(r#"{{"text":"question {i}"}}"#)));
        if events.len() >= n {
            break;
        }
        events.push(ev(kind::ASSISTANT, &format!(r#"{{"content":[{{"type":"text","text":"checking {i}"}},{{"type":"tool_use","id":"t{i}","name":"read","input":{{"path":"a{i}.txt"}}}}]}}"#)));
        if events.len() >= n {
            break;
        }
        events.push(ev(kind::TOOL_RESULT, &format!(r#"{{"tool_use_id":"t{i}","name":"read","content":"file body {i} with some text to parse and clone","is_error":false}}"#)));
        if events.len() >= n {
            break;
        }
        events.push(ev(
            kind::ASSISTANT,
            &format!(
                r#"{{"content":[{{"type":"text","text":"done {i}"}}],"stop_reason":"tool_calls"}}"#
            ),
        ));
        i += 1;
    }
    // Production-shaped identity: unique ids along a parent chain.
    for (idx, event) in events.iter_mut().enumerate() {
        event.id = i64::try_from(idx + 1).unwrap_or(0);
        event.parent_id = if idx == 0 {
            None
        } else {
            Some(i64::try_from(idx).unwrap_or(0))
        };
    }
    events
}

/// Baseline probe (W-3 Step 1): prints build_messages cost vs history size.
/// Ignored by default; run with --release -- --ignored --nocapture.
#[test]
#[ignore = "perf probe"]
fn bench_build_messages_cost() {
    use std::time::Instant;
    for n in [100usize, 500, 1000] {
        let events = bench_events(n);
        let reps = 200;
        let start = Instant::now();
        let mut total_len = 0usize;
        for _ in 0..reps {
            let msgs = build_messages(&events);
            total_len += msgs.as_array().map_or(0, Vec::len);
        }
        let el = start.elapsed();
        println!(
            "build_messages n={n} msgs={} reps={reps} elapsed_ms={:.3} us_per_call={:.1}",
            total_len / reps,
            el.as_secs_f64() * 1e3,
            el.as_micros() / u128::try_from(reps).unwrap_or(1)
        );
    }
    // Cumulative agent-loop shape: rebuild every prefix 1..=500.
    let events = bench_events(500);
    let start = Instant::now();
    let mut acc = 0usize;
    for end in 1..=events.len() {
        let msgs = build_messages(&events[..end]);
        acc += msgs.as_array().map_or(0, Vec::len);
    }
    println!(
        "cumulative full rebuild prefixes 1..=500 elapsed_ms={:.3} acc={acc}",
        start.elapsed().as_secs_f64() * 1e3
    );
    // Cumulative incremental shape (W-3 cache): same prefixes, one cache.
    let mut cache = MessageCache::new();
    let start = Instant::now();
    let mut acc = 0usize;
    for end in 1..=events.len() {
        let msgs = cache.build(&events[..end]);
        acc += msgs.as_array().map_or(0, Vec::len);
    }
    println!(
        "cumulative incremental prefixes 1..=500 elapsed_ms={:.3} acc={acc}",
        start.elapsed().as_secs_f64() * 1e3
    );
    assert_eq!(cache.build(&events), build_messages(&events));
}
