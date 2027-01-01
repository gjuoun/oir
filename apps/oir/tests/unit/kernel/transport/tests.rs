#[cfg(feature = "tls")]
use super::parse_retry_after_ms;
use super::{SseEvent, SseParser, StreamRequest, TransportError, post_stream};
mod suite {
    use super::{SseEvent, SseParser, TransportError};
    use crate::kernel::mcp::tests::mock_http::read_request;
    use tokio::io::{AsyncWriteExt, BufWriter};
    use tokio_util::sync::CancellationToken;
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
    async fn serve_once(chunks: Vec<Vec<u8>>) -> (String, tokio::task::JoinHandle<()>) {
        let __c1 = tokio::net::TcpListener::bind("127.0.0.1:0").await;
        let listener = __c1.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept");
            read_request(&mut sock).await;
            let mut w = BufWriter::new(&mut sock);
            for (i, chunk) in chunks.iter().enumerate() {
                if i > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
                w.write_all(chunk).await.expect("write chunk");
                w.flush().await.expect("flush chunk");
            }
        });
        (format!("http://{addr}/v1/chat/completions"), server)
    }
    async fn post(
        url: &str,
        headers: Vec<(String, String)>,
        on_event: impl FnMut(&SseEvent),
    ) -> Result<(), TransportError> {
        let request = super::StreamRequest {
            url: url.to_owned(),
            headers,
            body: b"{}".to_vec(),
        };
        super::post_stream(request, &CancellationToken::new(), on_event).await
    }
    fn header(name: &str, value: &str) -> Vec<(String, String)> {
        vec![(name.to_owned(), value.to_owned())]
    }
    #[tokio::test]
    async fn transport_streams_split_sse() {
        let head = b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\ndata: hel".to_vec();
        let tail = b"lo\n\ndata: world\n\n".to_vec();
        let (url, server) = serve_once(vec![head, tail]).await;
        let mut datas = Vec::new();
        let result = post(&url, header("content-type", "application/json"), |ev| {
            datas.push(ev.data.clone());
        })
        .await;
        server.await.expect("server task");
        result.expect("stream ok");
        assert_eq!(datas, vec!["hello".to_owned(), "world".to_owned()]);
    }
    #[tokio::test]
    async fn transport_maps_retry_after() {
        let response = b"HTTP/1.1 500 Internal Server Error\r\nretry-after-ms: 2500\r\ncontent-length: 4\r\nconnection: close\r\n\r\noops".to_vec();
        let (url, server) = serve_once(vec![response]).await;
        let result = post(&url, vec![], |_| {}).await;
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
        let __a0 = "https://api.example.com/v1/chat/completions";
        let result = post(__a0, vec![], |_| {}).await;
        let err = result.expect_err("https must error without the tls feature");
        let __a = err.message.contains("tls");
        assert!(__a, "error should name the disabled tls feature: {err:?}");
        assert!(!err.retryable, "{err:?}");
    }
    macro_rules! eq_cases {
        ($( $name:expr, $got:expr, $want:expr );+ $(;)?) => {
            $( assert_eq!($got, $want, "{}", $name); )+
        };
    }
    #[test]
    fn transport_sse_cases() {
        eq_cases! {
            "crlf line endings", collect(&[b"data: a\r\ndata: b\r\n\r\n"]), vec![ev(None, "a\nb")];
            "comment lines ignored", collect(&[b": keep-alive\ndata: x\n\n: another"]), vec![ev(None, "x")];
            "multiple data join", collect(&[b"data: {\"a\":\ndata: 1}\n\n"]), vec![ev(None, "{\"a\":\n1}")];
            "half line across feeds", collect(&[b"data: {\"x\":", b"1}\n", b"\n"]), vec![ev(None, "{\"x\":1}")];
            "tail line without newline", collect(&[b"data: 1\n\ndata: tail"]), vec![ev(None, "1"), ev(None, "tail")];
            "event without data does not dispatch", collect(&[b"event: ping\n\n"]), vec![];
            "event name recorded and reset", collect(&[b"event: message\ndata: hi\n\ndata: again\n\n"]), vec![ev(Some("message"), "hi"), ev(None, "again")];
            "data strips one space", collect(&[b"data:  two\n\ndata:one\n\ndata:\n\ndata: \n\n"]), vec![ev(None, " two"), ev(None, "one"), ev(None, ""), ev(None, "")];
            "utf8 split across feeds", collect(&[b"data: caf\xC3", b"\xA9\n\n"]), vec![ev(None, "caf\u{e9}")];
            "many events one feed", collect(&[b"data: 1\n\ndata: 2\n\ndata: 3\n\n"]), vec![ev(None, "1"), ev(None, "2"), ev(None, "3")];
            "finish noop", collect(&[b"data: a\n\n"]), vec![ev(None, "a")];
            "unknown fields ignored", collect(&[b"id: 7\nretry: 100\ndata: x\n\n"]), vec![ev(None, "x")]
        }
        let mut parser = SseParser::new();
        let mut out = Vec::new();
        parser.feed(b"data: tail\n", |ev| out.push(ev));
        assert!(out.is_empty(), "no blank line yet: {out:?}");
        parser.finish(|ev| out.push(ev));
        assert_eq!(out, vec![ev(None, "tail")]);
    }
}
