#[cfg(feature = "tls")]
use super::parse_retry_after_ms;
use super::{SseEvent, SseParser, StreamRequest, post_stream};

mod suite {
    use super::{SseEvent, SseParser};

    fn collect(feeds: &[&[u8]]) -> Vec<SseEvent> {
        let mut parser = SseParser::new();
        let mut out = Vec::new();
        for f in feeds {
            parser.feed(f, |ev| out.push(ev));
        }
        parser.finish(|ev| out.push(ev));
        out
    }

    fn ev(name: Option<&str>, data: &str) -> SseEvent {
        SseEvent {
            name: name.map(str::to_owned),
            data: data.to_owned(),
        }
    }

    async fn read_http_request(stream: &mut tokio::net::TcpStream) -> String {
        use tokio::io::AsyncReadExt;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let n = stream.read(&mut chunk).await.expect("read request");
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                continue;
            };
            let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
            let content_length: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0);
            if buf.len() >= pos + 4 + content_length {
                break;
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    }

    #[tokio::test]
    async fn transport_streams_split_sse() {
        use tokio::io::{AsyncWriteExt, BufWriter};
        use tokio_util::sync::CancellationToken;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept");
            read_http_request(&mut sock).await;
            let mut w = BufWriter::new(&mut sock);
            w.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\ndata: hel")
                .await
                .expect("write1");
            w.flush().await.expect("flush1");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            w.write_all(b"lo\n\ndata: world\n\n").await.expect("write2");
            w.flush().await.expect("flush2");
        });
        let cancel = CancellationToken::new();
        let mut datas = Vec::new();
        let result = super::post_stream(
            super::StreamRequest {
                url: format!("http://{addr}/v1/chat/completions"),
                headers: vec![("content-type".to_owned(), "application/json".to_owned())],
                body: b"{}".to_vec(),
            },
            &cancel,
            |ev| datas.push(ev.data.clone()),
        )
        .await;
        server.await.expect("server task");
        result.expect("stream ok");
        assert_eq!(datas, vec!["hello".to_owned(), "world".to_owned()]);
    }

    #[tokio::test]
    async fn http1_get_collects_body() {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            for (status, body) in [(200, "{\"data\":[]}"), (500, "boom")] {
                let (mut sock, _) = listener.accept().await.expect("accept");
                let req = read_http_request(&mut sock).await;
                assert!(req.starts_with("GET /v1/models HTTP/1.1"), "{req}");
                let resp = format!(
                    "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).await.expect("write");
            }
        });
        let headers = vec![("authorization".to_owned(), "Bearer k".to_owned())];
        let ok = crate::kernel::transport::get_buffered(
            &format!("http://{addr}/v1/models"),
            &headers,
            std::time::Duration::from_secs(5),
        )
        .await
        .expect("get");
        assert_eq!(ok.status, 200);
        assert_eq!(String::from_utf8_lossy(&ok.body), "{\"data\":[]}");
        let fail = crate::kernel::transport::get_buffered(
            &format!("http://{addr}/v1/models"),
            &headers,
            std::time::Duration::from_secs(5),
        )
        .await
        .expect("get 500");
        assert_eq!(fail.status, 500);
        assert_eq!(String::from_utf8_lossy(&fail.body), "boom");
        server.await.expect("server task");
    }

    #[tokio::test]
    async fn transport_maps_retry_after() {
        use tokio::io::AsyncWriteExt;
        use tokio_util::sync::CancellationToken;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept");
            read_http_request(&mut sock).await;
            sock.write_all(
                b"HTTP/1.1 500 Internal Server Error\r\nretry-after-ms: 2500\r\ncontent-length: 4\r\nconnection: close\r\n\r\noops",
            )
            .await
            .expect("write");
        });
        let cancel = CancellationToken::new();
        let result = super::post_stream(
            super::StreamRequest {
                url: format!("http://{addr}/v1/chat/completions"),
                headers: vec![],
                body: b"{}".to_vec(),
            },
            &cancel,
            |_| {},
        )
        .await;
        server.await.expect("server task");
        let err = result.expect_err("500 is an error");
        assert_eq!(err.status, Some(500));
        assert!(err.retryable, "{err:?}");
        assert_eq!(err.retry_after_ms, Some(2500));
        assert_eq!(err.message, "oops");
    }

    #[cfg(feature = "tls")]
    #[test]
    fn transport_stream_parse_retry_after_seconds() {
        let mut headers = vec![("Retry-After".to_owned(), "3".to_owned())];
        assert_eq!(super::parse_retry_after_ms(&headers), Some(3000));
        headers.push(("retry-after-ms".to_owned(), "42".to_owned()));
        assert_eq!(super::parse_retry_after_ms(&headers), Some(42));
    }

    #[cfg(not(feature = "tls"))]
    #[tokio::test]
    async fn lite_tls_disabled_https_post_errors() {
        use tokio_util::sync::CancellationToken;
        let cancel = CancellationToken::new();
        let result = super::post_stream(
            super::StreamRequest {
                url: "https://api.example.com/v1/chat/completions".to_owned(),
                headers: vec![],
                body: b"{}".to_vec(),
            },
            &cancel,
            |_| {},
        )
        .await;
        let err = result.expect_err("https must error without the tls feature");
        assert!(
            err.message.contains("tls"),
            "error should name the disabled tls feature: {err:?}"
        );
        assert!(!err.retryable, "{err:?}");
    }

    #[test]
    fn transport_sse_crlf_line_endings() {
        let out = collect(&[b"data: a\r\ndata: b\r\n\r\n"]);
        assert_eq!(out, vec![ev(None, "a\nb")]);
    }

    #[test]
    fn transport_sse_comment_lines_ignored() {
        let out = collect(&[b": keep-alive\ndata: x\n\n: another"]);
        assert_eq!(out, vec![ev(None, "x")]);
    }

    #[test]
    fn transport_sse_multiple_data_join() {
        let out = collect(&[b"data: {\"a\":\ndata: 1}\n\n"]);
        assert_eq!(out, vec![ev(None, "{\"a\":\n1}")]);
    }

    #[test]
    fn transport_sse_half_line_across_feeds() {
        let out = collect(&[b"data: {\"x\":", b"1}\n", b"\n"]);
        assert_eq!(out, vec![ev(None, "{\"x\":1}")]);
    }

    #[test]
    fn transport_sse_tail_event_flushed_by_finish() {
        let mut parser = SseParser::new();
        let mut out = Vec::new();
        parser.feed(b"data: tail\n", |ev| out.push(ev));
        assert!(out.is_empty(), "no blank line yet: {out:?}");
        parser.finish(|ev| out.push(ev));
        assert_eq!(out, vec![ev(None, "tail")]);
    }

    #[test]
    fn transport_sse_tail_line_without_newline() {
        let out = collect(&[b"data: 1\n\ndata: tail"]);
        assert_eq!(out, vec![ev(None, "1"), ev(None, "tail")]);
    }

    #[test]
    fn transport_sse_event_without_data_does_not_dispatch() {
        let mut parser = SseParser::new();
        let mut out = Vec::new();
        parser.feed(b"event: ping\n\n", |ev| out.push(ev));
        parser.finish(|ev| out.push(ev));
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn transport_sse_event_name_recorded_and_reset() {
        let out = collect(&[b"event: message\ndata: hi\n\ndata: again\n\n"]);
        assert_eq!(out, vec![ev(Some("message"), "hi"), ev(None, "again")]);
    }

    #[test]
    fn transport_sse_data_strips_one_space() {
        let out = collect(&[b"data:  two\n\ndata:one\n\ndata:\n\ndata: \n\n"]);
        assert_eq!(
            out,
            vec![
                ev(None, " two"),
                ev(None, "one"),
                ev(None, ""),
                ev(None, "")
            ]
        );
    }

    #[test]
    fn transport_sse_utf8_split_across_feeds() {
        let out = collect(&[b"data: caf\xC3", b"\xA9\n\n"]);
        assert_eq!(out, vec![ev(None, "caf\u{e9}")]);
    }

    #[test]
    fn transport_sse_many_events_one_feed() {
        let out = collect(&[b"data: 1\n\ndata: 2\n\ndata: 3\n\n"]);
        assert_eq!(out, vec![ev(None, "1"), ev(None, "2"), ev(None, "3")]);
    }

    #[test]
    fn transport_sse_finish_noop() {
        let out = collect(&[b"data: a\n\n"]);
        assert_eq!(out, vec![ev(None, "a")]);
    }

    #[test]
    fn transport_sse_unknown_fields_ignored() {
        let out = collect(&[b"id: 7\nretry: 100\ndata: x\n\n"]);
        assert_eq!(out, vec![ev(None, "x")]);
    }
}
