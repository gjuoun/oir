mod suite {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use crate::kernel::catalog::{Credential, ModelCaps, ModelSpec, WireApi};
    use crate::kernel::llm::{RetryPolicy, StreamOptions};

    async fn read_request(stream: &mut tokio::net::TcpStream) -> Vec<u8> {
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
        buf
    }

    fn http_response(status: &str, extra_headers: &str, body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status}\r\n{extra_headers}content-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn start_mock<F>(handler: F) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>)
    where
        F: Fn(usize) -> Vec<u8> + Send + Sync + 'static,
    {
        let count = Arc::new(AtomicUsize::new(0));
        let counter = count.clone();
        let handler = Arc::new(handler);
        // Bind synchronously via a oneshot-carried addr: use blocking std
        // listener to get the addr before spawning the async accept loop.
        let std_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind std");
        let addr = std_listener.local_addr().expect("addr");
        std_listener.set_nonblocking(true).expect("nonblocking");
        let listener = tokio::net::TcpListener::from_std(std_listener).expect("tokio listener");
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let n = counter.fetch_add(1, Ordering::SeqCst) + 1;
                let _ = read_request(&mut sock).await;
                let response = handler(n);
                let _ = sock.write_all(&response).await;
                let _ = sock.flush().await;
            }
        });
        (format!("http://{addr}/v1"), count, task)
    }

    type CapturedRequests = Arc<std::sync::Mutex<Vec<String>>>;

    fn start_mock_capturing<F>(
        handler: F,
    ) -> (
        String,
        Arc<AtomicUsize>,
        CapturedRequests,
        tokio::task::JoinHandle<()>,
    )
    where
        F: Fn(usize) -> Vec<u8> + Send + Sync + 'static,
    {
        let count = Arc::new(AtomicUsize::new(0));
        let counter = count.clone();
        let requests: Arc<std::sync::Mutex<Vec<String>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = requests.clone();
        let handler = Arc::new(handler);
        let std_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind std");
        let addr = std_listener.local_addr().expect("addr");
        std_listener.set_nonblocking(true).expect("nonblocking");
        let listener = tokio::net::TcpListener::from_std(std_listener).expect("tokio listener");
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let n = counter.fetch_add(1, Ordering::SeqCst) + 1;
                let raw = read_request(&mut sock).await;
                captured
                    .lock()
                    .expect("requests lock")
                    .push(String::from_utf8_lossy(&raw).into_owned());
                let response = handler(n);
                let _ = sock.write_all(&response).await;
                let _ = sock.flush().await;
            }
        });
        (format!("http://{addr}/v1"), count, requests, task)
    }

    fn mock_opts(base_url: String) -> StreamOptions {
        StreamOptions {
            spec: Some(ModelSpec {
                id: "group/flash".to_owned(),
                wire: WireApi::Completions,
                base_url,
                credential: Credential::ApiKey("acme".to_owned()),
                caps: ModelCaps::default(),
            }),
            api_key: Some("test-key".to_owned()),
            policy: Some(RetryPolicy::zero_delay()),
            ..StreamOptions::default()
        }
    }

    fn mock_opts_for(base_url: String, id: &str, wire: WireApi, secret: &str) -> StreamOptions {
        StreamOptions {
            spec: Some(ModelSpec {
                id: id.to_owned(),
                wire,
                base_url,
                credential: Credential::ApiKey(secret.to_owned()),
                caps: ModelCaps::default(),
            }),
            api_key: Some("test-key".to_owned()),
            policy: Some(RetryPolicy::zero_delay()),
            ..StreamOptions::default()
        }
    }
    #[test]
    #[ignore = "perf probe; run with --ignored --nocapture"]
    fn perf_c1_opts_probe() {
        use crate::kernel::catalog::{InputModality, ThinkingLevelMap};
        use crate::kernel::config::CacheRetention;
        use crate::kernel::llm::{StreamOptions, StreamOpts};
        use crate::kernel::wire::resolve_effort;
        use std::collections::BTreeMap;
        use std::hint::black_box;
        use std::time::Instant;

        let levels: BTreeMap<String, Option<String>> = [
            ("low", Some("low")),
            ("medium", Some("high")),
            ("high", None),
            ("xhigh", Some("max")),
            ("max", Some("max")),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.map(str::to_owned)))
        .collect();
        let spec = ModelSpec {
            id: "group/flash".to_owned(),
            wire: WireApi::Completions,
            base_url: "http://localhost:8080/v1".to_owned(),
            credential: Credential::ApiKey("sk-test-0123456789".to_owned()),
            caps: ModelCaps {
                name: Some("Flash".to_owned()),
                reasoning: true,
                efforts: ["low", "medium", "high", "xhigh", "max"]
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect(),
                fast_tier: "priority".to_owned(),
                input: vec![InputModality::Text, InputModality::Image],
                thinking_level_map: ThinkingLevelMap { levels },
                ..ModelCaps::default()
            },
        };
        let opts = StreamOptions {
            spec: Some(spec.clone()),
            api_key: Some("k".repeat(32)),
            policy: Some(RetryPolicy::zero_delay()),
            effort: "high".to_owned(),
            fast: true,
            cache_retention: CacheRetention::Short,
            cache_key: "session-000000000000000000000000".to_owned(),
        };
        let n = 2000usize;

        let t = Instant::now();
        for _ in 0..n {
            black_box(black_box(StreamOpts::from(black_box(&opts))));
        }
        println!(
            "StreamOpts::from: {} ns/call",
            t.elapsed().as_nanos() / n as u128
        );

        let t = Instant::now();
        for _ in 0..n {
            black_box(black_box(&spec).clone());
        }
        println!(
            "ModelSpec::clone: {} ns/call",
            t.elapsed().as_nanos() / n as u128
        );

        let t = Instant::now();
        for _ in 0..n {
            black_box(resolve_effort(black_box(&spec), black_box("medium")));
        }
        println!(
            "resolve_effort (map): {} ns/call",
            t.elapsed().as_nanos() / n as u128
        );
    }

    const SSE_OK: &str = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"Hello \"},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"world\"},\"finish_reason\":\"stop\"}]}\n\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}\n\n",
        "data: [DONE]\n\n",
    );

    mod compact_retention;
    mod live;
    mod stream;
    mod wire;
}
