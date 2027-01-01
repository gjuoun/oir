use super::*;
#[tokio::test]
async fn compact_prefix_cached_request_reuses_loop_system_and_tools() {
    let mut fx = fixture("compact-prefix");
    let __a0 = &mut fx;
    let __a1 = "start the task";
    let __a2 = "seed.txt";
    seed_compaction_history(__a0, __a1, __a2, &"LARGE-TOOL-RESULT-MARKER ".repeat(400));
    let summary = text_sse("SUMMARY-OF-HISTORY");
    let final_text = text_sse("final after compaction");
    let (base, bodies, server) = sse_mock(vec![summary, final_text]);
    let cancel = CancellationToken::new();
    let p = TurnParams {
        context_window: 1024,
        max_tokens: 0,
        ..params()
    };
    let (res, _texts) = run_turn_collect(&mut fx, "continue", opts_for(&base), &p, &cancel).await;
    let outcome = res.expect("no hang").expect("turn ok");
    server.abort();
    assert_stop(&outcome, "end_turn");
    let requests = bodies_len(&bodies, 2, "compaction request then loop request").expect("bodies");
    has(&requests[0], "Summarize this conversation so far");
    let compaction_body = request_json(&requests[0]);
    let loop_body = request_json(&requests[1]);
    let compaction_system = system_text(&compaction_body);
    let loop_system = system_text(&loop_body);
    has(&loop_system, "<codemode>");
    assert_eq!(compaction_system, loop_system);
    assert_eq!(declared_tool_names(&compaction_body), ["codemode"]);
    assert_eq!(declared_tool_names(&loop_body), ["codemode"]);
}
