mod suite {
    use super::super::{SSE_OK, http_response, mock_opts, start_mock, start_mock_capturing};
    use crate::kernel::llm::stream::stream_inner;
    use crate::kernel::llm::{
        LlmError, Request, StreamDelta, StreamResult, retry_delay_ms, stream_with_owned,
    };
    use std::cell::RefCell;
    use std::sync::atomic::Ordering;
    use tokio_util::sync::CancellationToken;
    type CallResult = Result<StreamResult, LlmError>;
    async fn run_inner(base: &str, deltas: &RefCell<Vec<StreamDelta>>) -> CallResult {
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            stream_inner(
                &Request::text("group/flash", "hi"),
                |d| deltas.borrow_mut().push(d),
                &CancellationToken::new(),
                &mock_opts(base),
            ),
        )
        .await
        .expect("no hang")
    }
    fn retry_then_ok(n: usize) -> Vec<u8> {
        if n == 1 {
            http_response("500 Internal Server Error", "", "oops")
        } else {
            http_response("200 OK", "content-type: text/event-stream\r\n", SSE_OK)
        }
    }
    #[tokio::test]
    async fn llm_stream_cases() {
        let (base, count, server) = start_mock(retry_then_ok);
        let deltas: RefCell<Vec<StreamDelta>> = RefCell::new(Vec::new());
        let result = run_inner(&base, &deltas).await;
        server.abort();
        let result = result.expect("second attempt succeeds");
        assert_eq!(count.load(Ordering::SeqCst), 2, "exactly two requests");
        assert_eq!(result.text, "Hello world");
        assert_eq!(result.stop_reason.as_deref(), Some("end_turn"));
        assert_eq!(result.usage.input_tokens, 3);
        assert_eq!(result.usage.output_tokens, 2);
        let texts: Vec<String> = deltas
            .borrow()
            .iter()
            .filter_map(|d| match d {
                StreamDelta::Text(t) => Some(t.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["Hello ".to_owned(), "world".to_owned()]);
        assert!(matches!(
            deltas.borrow().last(),
            Some(StreamDelta::Done { .. })
        ));
        let (base, count, bodies, server) = start_mock_capturing(retry_then_ok);
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            stream_with_owned(
                Request::text("group/flash", "hi"),
                |_| {},
                &CancellationToken::new(),
                &mock_opts(&base),
            ),
        )
        .await
        .expect("no hang");
        server.abort();
        let result = result.expect("second attempt succeeds");
        assert_eq!(count.load(Ordering::SeqCst), 2, "exactly two requests");
        assert_eq!(result.text, "Hello world");
        {
            let bodies = bodies.lock().expect("bodies lock");
            assert_eq!(bodies.len(), 2);
            for body in bodies.iter() {
                assert!(body.contains("hi"), "retry body keeps messages: {body}");
            }
        }
        let (base, _count, server) =
            start_mock(|_| http_response("200 OK", "content-type: text/event-stream\r\n", SSE_OK));
        let result = run_inner(&base, &RefCell::new(Vec::new())).await;
        server.abort();
        let result = result.expect("stream succeeds");
        assert!(result.ttft_ms.is_some(), "ttft recorded");
        assert!(result.decode_ms.is_some(), "decode recorded");
        let (base, count, server) =
            start_mock(|_| http_response("500 Internal Server Error", "", "oops"));
        let result = run_inner(&base, &RefCell::new(Vec::new())).await;
        server.abort();
        let err = result.expect_err("always 500");
        assert!(err.retryable(), "{err:?}");
        assert_eq!(count.load(Ordering::SeqCst), 8, "exactly 8 attempts");
        match err {
            LlmError::Transport(e) => assert_eq!(e.status, Some(500)),
            other => panic!("expected transport 500, got {other:?}"),
        }
        for (attempt, retry_after, expected) in [
            (1, None, 1000),
            (2, None, 2000),
            (3, None, 4000),
            (4, None, 8000),
            (100, None, 60_000),
            (1, Some(5000), 5000),
            (1, Some(10_000_000), 300_000),
            (0, None, 0),
        ] {
            let __a = retry_delay_ms(attempt, retry_after);
            let __b = expected;
            assert_eq!(__a, __b, "attempt={attempt} retry_after={retry_after:?}");
        }
    }
}
