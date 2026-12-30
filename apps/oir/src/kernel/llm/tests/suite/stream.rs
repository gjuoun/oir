mod suite {
    use std::cell::RefCell;
    use std::sync::atomic::Ordering;

    use tokio_util::sync::CancellationToken;

    use super::super::{SSE_OK, http_response, mock_opts, start_mock, start_mock_capturing};
    use crate::kernel::llm::stream::stream_inner;
    use crate::kernel::llm::{LlmError, Request, StreamDelta, retry_delay_ms, stream_with_owned};

    #[tokio::test]
    async fn llm_retries_before_output() {
        let (base, count, server) = start_mock(|n| {
            if n == 1 {
                http_response("500 Internal Server Error", "", "oops")
            } else {
                http_response("200 OK", "content-type: text/event-stream\r\n", SSE_OK)
            }
        });
        let deltas: RefCell<Vec<StreamDelta>> = RefCell::new(Vec::new());
        let cancel = CancellationToken::new();
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            stream_inner(
                &Request::text("group/flash", "hi"),
                |d| deltas.borrow_mut().push(d),
                &cancel,
                &mock_opts(base),
            ),
        )
        .await
        .expect("no hang");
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
    }

    #[tokio::test]
    async fn llm_owned_retry_restores_messages() {
        let (base, count, bodies, server) = start_mock_capturing(|n| {
            if n == 1 {
                http_response("500 Internal Server Error", "", "oops")
            } else {
                http_response("200 OK", "content-type: text/event-stream\r\n", SSE_OK)
            }
        });
        let cancel = CancellationToken::new();
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            stream_with_owned(
                Request::text("group/flash", "hi"),
                |_| {},
                &cancel,
                &mock_opts(base),
            ),
        )
        .await
        .expect("no hang");
        server.abort();
        let result = result.expect("second attempt succeeds");
        assert_eq!(count.load(Ordering::SeqCst), 2, "exactly two requests");
        assert_eq!(result.text, "Hello world");
        let bodies = bodies.lock().expect("bodies lock");
        assert_eq!(bodies.len(), 2);
        for body in bodies.iter() {
            assert!(body.contains("hi"), "retry body keeps messages: {body}");
        }
    }

    #[tokio::test]
    async fn llm_stream_reports_ttft_and_decode() {
        let (base, _count, server) =
            start_mock(|_| http_response("200 OK", "content-type: text/event-stream\r\n", SSE_OK));
        let cancel = CancellationToken::new();
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            stream_inner(
                &Request::text("group/flash", "hi"),
                |_| {},
                &cancel,
                &mock_opts(base),
            ),
        )
        .await
        .expect("no hang");
        server.abort();
        let result = result.expect("stream succeeds");
        assert!(result.ttft_ms.is_some(), "ttft recorded");
        assert!(result.decode_ms.is_some(), "decode recorded");
    }

    #[tokio::test]
    async fn llm_stops_at_max_attempts() {
        let (base, count, server) =
            start_mock(|_| http_response("500 Internal Server Error", "", "oops"));
        let cancel = CancellationToken::new();
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            stream_inner(
                &Request::text("group/flash", "hi"),
                |_| {},
                &cancel,
                &mock_opts(base),
            ),
        )
        .await
        .expect("no hang");
        server.abort();
        let err = result.expect_err("always 500");
        assert!(err.retryable(), "{err:?}");
        assert_eq!(count.load(Ordering::SeqCst), 8, "exactly 8 attempts");
        match err {
            LlmError::Transport(e) => assert_eq!(e.status, Some(500)),
            other => panic!("expected transport 500, got {other:?}"),
        }
    }

    #[test]
    fn llm_retry_delay_policy() {
        assert_eq!(retry_delay_ms(1, None), 1000);
        assert_eq!(retry_delay_ms(2, None), 2000);
        assert_eq!(retry_delay_ms(3, None), 4000);
        assert_eq!(retry_delay_ms(4, None), 8000);
        assert_eq!(retry_delay_ms(100, None), 60_000);
        assert_eq!(retry_delay_ms(1, Some(5000)), 5000);
        assert_eq!(retry_delay_ms(1, Some(10_000_000)), 300_000);
        assert_eq!(retry_delay_ms(0, None), 0);
    }
}
