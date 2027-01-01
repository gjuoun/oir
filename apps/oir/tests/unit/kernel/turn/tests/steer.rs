use super::*;
#[tokio::test]
async fn turn_steer_injected_at_step_boundary() {
    let mut fx = fixture("steer-boundary");
    let seed = fx.dir.join("seed.txt");
    std::fs::write(&seed, "hello from seed\n").expect("seed file");
    let args = json!({ "path": seed.to_string_lossy() }).to_string();
    let steer = VecSteer::default();
    let steer_in_handler = steer.clone();
    let (base, bodies, server) = mock_http::start(move |n| {
        if n == 1 {
            steer_in_handler.push("focus on the next part");
            tc("call_1", "read", &args)
        } else {
            tr("done reading")
        }
    });
    let p = TurnParams {
        steer: steer.source(),
        ..params()
    };
    let cancel = CancellationToken::new();
    let (res, texts) =
        run_turn_collect(&mut fx, "read seed.txt", opts_for(&base), &p, &cancel).await;
    ok(&server, res, 2);
    assert_eq!(texts.concat(), "done reading");
    let requests = bodies_len(&bodies, 2, "two model requests").expect("bodies");
    has(&requests[1], "focus on the next part");
    drop(requests);
    let __a = &kinds(&fx.store, &fx.sid);
    let __b = &["user", "assistant", "tool_result", "steer", "assistant"];
    assert_eq!(__a, __b);
}
#[tokio::test]
async fn turn_steer_on_final_step_starts_another_step() {
    let mut fx = fixture("steer-final");
    let steer = VecSteer::default();
    let steer_in_handler = steer.clone();
    let (base, bodies, server) = mock_http::start(move |n| {
        if n == 1 {
            steer_in_handler.push("one more thing");
            tr("first answer")
        } else {
            tr("second answer")
        }
    });
    let p = TurnParams {
        steer: steer.source(),
        ..params()
    };
    let cancel = CancellationToken::new();
    let (res, texts) = run_turn_collect(&mut fx, "hello", opts_for(&base), &p, &cancel).await;
    ok(&server, res, 2);
    assert_eq!(texts.concat(), "first answersecond answer");
    let requests = bodies.lock().expect("bodies");
    assert_eq!(requests.len(), 2);
    has(&requests[1], "one more thing");
}
