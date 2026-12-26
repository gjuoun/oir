use super::*;

#[tokio::test]
async fn turn_steer_injected_at_step_boundary() {
    let mut fx = fixture("steer-boundary");
    let seed = fx.dir.join("seed.txt");
    std::fs::write(&seed, "hello from seed\n").expect("seed file");
    let args = serde_json::to_string(&json!({ "path": seed.to_string_lossy() })).unwrap();
    let first = tool_call_sse("call_1", "read", &args);
    let steer = VecSteer::default();
    let steer_in_handler = steer.clone();
    let (base, bodies, server) = start_mock(move |n| {
        if n == 1 {
            steer_in_handler.push("focus on the next part");
            http_response("200 OK", "content-type: text/event-stream\r\n", &first)
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("done reading"),
            )
        }
    });
    let p = TurnParams {
        steer: steer.source(),
        ..params(10)
    };
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "read seed.txt",
            &p,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |t: &str| texts.push(t.to_owned()),
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    assert_eq!(texts.concat(), "done reading");
    let requests = bodies.lock().expect("bodies");
    assert_eq!(requests.len(), 2, "two model requests");
    assert!(
        requests[1].contains("focus on the next part"),
        "steer text reaches the next model call: {}",
        requests[1]
    );
    drop(requests);
    assert_eq!(
        kinds(&fx.store, &fx.sid),
        ["user", "assistant", "tool_result", "steer", "assistant"]
    );
}

#[tokio::test]
async fn turn_steer_on_final_step_starts_another_step() {
    let mut fx = fixture("steer-final");
    let steer = VecSteer::default();
    let steer_in_handler = steer.clone();
    let (base, bodies, server) = start_mock(move |n| {
        if n == 1 {
            steer_in_handler.push("one more thing");
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("first answer"),
            )
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("second answer"),
            )
        }
    });
    let p = TurnParams {
        steer: steer.source(),
        ..params(10)
    };
    let cancel = CancellationToken::new();
    let mut texts: Vec<String> = Vec::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "hello",
            &p,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |t: &str| texts.push(t.to_owned()),
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    assert_eq!(texts.concat(), "first answersecond answer");
    let requests = bodies.lock().expect("bodies");
    assert_eq!(requests.len(), 2);
    assert!(requests[1].contains("one more thing"), "{}", requests[1]);
}
