mod suite {
    use crate::kernel::catalog::{ModelCaps, WireApi};
    use crate::kernel::llm::{RetryPolicy, StreamOptions};
    use crate::kernel::mcp::tests::fixtures::model_spec;
    pub(crate) use crate::kernel::mcp::tests::mock_http::{
        self, http_response, read_request_bytes as read_request,
    };
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::AsyncWriteExt;
    fn start_mock_impl<F>(
        handler: F,
        capture: bool,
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
        let requests: CapturedRequests = Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = requests.clone();
        let handler = Arc::new(handler);
        // Bind synchronously: a blocking std listener yields the addr
        // before spawning the async accept loop.
        let (base, listener) = mock_http::bind();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let n = counter.fetch_add(1, Ordering::SeqCst) + 1;
                let raw = read_request(&mut sock).await;
                if capture {
                    captured
                        .lock()
                        .expect("requests lock")
                        .push(String::from_utf8_lossy(&raw).into_owned());
                }
                let response = handler(n);
                let _ = sock.write_all(&response).await;
                let _ = sock.flush().await;
            }
        });
        (base, count, requests, task)
    }
    fn start_mock<F>(handler: F) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>)
    where
        F: Fn(usize) -> Vec<u8> + Send + Sync + 'static,
    {
        let (url, count, _requests, task) = start_mock_impl(handler, false);
        (url, count, task)
    }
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
        start_mock_impl(handler, true)
    }
    type CapturedRequests = Arc<std::sync::Mutex<Vec<String>>>;
    fn mock_opts(base_url: &str) -> StreamOptions {
        mock_opts_for(base_url, "group/flash", WireApi::Completions, "acme")
    }
    fn mock_opts_for(base_url: &str, id: &str, wire: WireApi, secret: &str) -> StreamOptions {
        StreamOptions {
            spec: Some(model_spec(id, wire, base_url, secret)),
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
        use crate::kernel::mcp::tests::fixtures::model_spec_caps;
        use crate::kernel::wire::resolve_effort;
        use std::collections::BTreeMap;
        use std::hint::black_box;
        use std::time::Instant;
        fn timed<T>(name: &str, n: usize, mut f: impl FnMut() -> T) {
            let t = Instant::now();
            for _ in 0..n {
                black_box(black_box(f()));
            }
            println!("{name}: {} ns/call", t.elapsed().as_nanos() / n as u128);
        }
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
        let spec = model_spec_caps(
            "group/flash",
            WireApi::Completions,
            "http://localhost:8080/v1",
            "test-key-0123456789",
            ModelCaps {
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
        );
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
        timed("StreamOpts::from", n, || StreamOpts::from(&opts));
        timed("ModelSpec::clone", n, || spec.clone());
        timed("resolve_effort (map)", n, || {
            resolve_effort(&spec, "medium")
        });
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
