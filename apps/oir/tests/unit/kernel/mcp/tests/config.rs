use super::*;
#[test]
fn mcp_wire_names() {
    assert_eq!(wire_name("echo", "echo"), "mcp__echo__echo");
    let pair = parse_wire_name("mcp__echo__echo");
    assert_eq!(pair, Some(("echo", "echo")));
    let nested = parse_wire_name("mcp__my-server__a__b");
    assert_eq!(nested, Some(("my-server", "a__b")));
    assert_eq!(parse_wire_name("read"), None);
    assert_eq!(parse_wire_name("mcp__echo__"), None);
    assert_eq!(parse_wire_name("mcp____tool"), None);
}
#[test]
fn mcp_config_parse_http_only() {
    let e = env(&[]);
    let body = r#"{"servers":{
        "web":{"url":"http://127.0.0.1:8080/mcp","headers":{"X-Test":"literal"}}
    }}"#;
    let cfg = parse(body, &e).expect("parse http server");
    let headers = vec![("X-Test".into(), "literal".into())];
    let transport = McpTransport::Http {
        url: "http://127.0.0.1:8080/mcp".into(),
        headers,
    };
    let want = McpServerConfig {
        name: "web".into(),
        transport,
    };
    assert_eq!(cfg, vec![want]);
    let body = r#"{"mcpServers":{"a":{"url":"http://127.0.0.1:1/mcp"}}}"#;
    let alias = parse(body, &e).expect("mcpServers alias");
    assert_eq!(alias.len(), 1);
    assert_eq!(alias[0].name, "a");
    let body = r#"{"servers":{"echo":{"command":"python3","args":["srv.py"]}}}"#;
    let cfg = parse(body, &e).expect("parse inferred stdio server");
    let transport = McpTransport::Stdio {
        command: "python3".into(),
        args: vec!["srv.py".into()],
        env: vec![],
    };
    let want = McpServerConfig {
        name: "echo".into(),
        transport,
    };
    assert_eq!(cfg, vec![want]);
}
#[test]
fn mcp_config_env_ref_resolution() {
    let body = r#"{"servers":{
        "b":{"url":"https://mcp.example/mcp","headers":{"Authorization":"Bearer ${API_KEY}"}}
    }}"#;
    let cfg = parse(body, &env(&[("API_KEY", "secret-1")])).expect("resolve env refs");
    let want = McpTransport::Http {
        url: "https://mcp.example/mcp".into(),
        headers: vec![("Authorization".into(), "Bearer secret-1".into())],
    };
    assert_eq!(cfg[0].transport, want);
    let body = r#"{"servers":{"a":{"url":"https://mcp.example/mcp","headers":{"TOKEN":"${MISSING_VAR}"}}}}"#;
    let err = parse(body, &env(&[])).unwrap_err();
    assert!(err.contains('a'), "{err}");
    assert!(err.contains("TOKEN"), "{err}");
    assert!(err.contains("MISSING_VAR"), "{err}");
    let body = r#"{"servers":{"a":{"url":"https://mcp.example/mcp","headers":{"TOKEN":{"keychain":"tok"}}}}}"#;
    let keychain = parse(body, &env(&[])).unwrap_err();
    assert!(keychain.contains("${VAR}"), "{keychain}");
}
#[test]
fn mcp_config_validation_errors() {
    let cases: &[(&str, &str)] = &[
        (
            r#"{"servers":{"a":{"command":"x","url":"http://127.0.0.1:1/mcp"}}}"#,
            "not both",
        ),
        (r#"{"servers":{"a":{}}}"#, "url is required"),
        (
            r#"{"servers":{"bad_name":{"url":"http://127.0.0.1:1/mcp"}}}"#,
            "[A-Za-z0-9-]",
        ),
        (
            r#"{"servers":{"":{"url":"http://127.0.0.1:1/mcp"}}}"#,
            "empty",
        ),
        (
            r#"{"servers":{"a":{"url":"https://example.com/mcp","headers":{"K":{"keychain":"x"}}}}}"#,
            "${VAR}",
        ),
        (
            r#"{"servers":{"a":{"command":"x","headers":{"X":"y"}}}}"#,
            "headers",
        ),
        (
            r#"{"servers":{"a":{"url":"https://example.com/mcp","env":{"K":"v"}}}}"#,
            "env",
        ),
        (
            r#"{"servers":{"a":{"type":"stdio"}}}"#,
            "command is required",
        ),
        (r#"{"servers":{"a":{"type":"sse"}}}"#, "url is required"),
        (r#"{"servers":{"a":{"type":"http"}}}"#, "url is required"),
        (
            r#"{"servers":{"a":{"type":"websocket","url":"https://example.com/mcp"}}}"#,
            "unknown",
        ),
        (
            r#"{"servers":{"a":{"type":"stdio","command":"x","args":"-y"}}}"#,
            "args must be an array of strings",
        ),
        (
            r#"{"servers":{"a":{"type":"stdio","command":"x","args":[1]}}}"#,
            "args must be an array of strings",
        ),
        (
            r#"{"servers":{"a":{"type":"stdio","command":"x","env":{"A=B":"v"}}}}"#,
            "invalid environment variable name",
        ),
        (
            r#"{"servers":{"a":{"type":"stdio","command":"x","env":{"":"v"}}}}"#,
            "invalid environment variable name",
        ),
        (
            r#"{"servers":{"a":{"type":"stdio","command":"x","env":{"K":"${MISSING_VAR}"}}}}"#,
            "MISSING_VAR",
        ),
        (
            r#"{"servers":{"a":{"type":"stdio","command":"x","env":["K"]}}}"#,
            "env must be an object",
        ),
        (
            r#"{"servers":{"a":{"type":"http","url":"https://example.com/mcp","args":["x"]}}}"#,
            "args",
        ),
        (
            r#"{"servers":{"a":{"type":42,"url":"https://example.com/mcp"}}}"#,
            "type must be a string",
        ),
        (
            r#"{"servers":{"a":{"type":"stdio","command":42}}}"#,
            "command must be a string",
        ),
    ];
    let e = env(&[]);
    for (body, needle) in cases {
        let err = parse(body, &e).expect_err(body);
        let hit = err.to_lowercase().contains(&needle.to_lowercase());
        assert!(hit, "body {body}: expected {needle:?} in {err:?}");
    }
    for url in [
        "http://localhost:8080/mcp",
        "http://127.0.0.1:1/mcp",
        "http://127.2.3.4/mcp",
        "http://[::1]:9/mcp",
        "http://qinglong:5009/mcp",
        "http://example.com/mcp",
    ] {
        let body = format!(r#"{{"servers":{{"a":{{"url":"{url}"}}}}}}"#);
        parse(&body, &e).unwrap_or_else(|e| panic!("{url}: {e}"));
    }
}
#[test]
fn mcp_config_transports() {
    let e = env(&[]);
    let cfg = parse(r"{}", &e).expect("empty value");
    assert_eq!(cfg, []);
    let cfg = parse(r#"{"mcpServers":{}}"#, &e).expect("empty servers");
    assert_eq!(cfg, []);
    let body = r#"{"servers":{"legacy":{"type":"sse","url":"http://127.0.0.1:9/sse","headers":{"X-Test":"literal"}}}}"#;
    let cfg = parse(body, &e).expect("parse sse server");
    let want = McpTransport::Sse {
        url: "http://127.0.0.1:9/sse".into(),
        headers: vec![("X-Test".into(), "literal".into())],
    };
    assert_eq!(cfg[0].transport, want);
    let body = r#"{"servers":{"legacy":{"transport":"sse","url":"https://example.com/sse"}}}"#;
    let cfg = parse(body, &e).expect("parse sse via transport alias");
    assert!(matches!(cfg[0].transport, McpTransport::Sse { .. }));
    for body in [
        r#"{"servers":{"a":{"url":"https://example.com/mcp"}}}"#,
        r#"{"servers":{"a":{"type":"http","url":"https://example.com/mcp"}}}"#,
        r#"{"servers":{"a":{"type":"streamable-http","url":"https://example.com/mcp"}}}"#,
        r#"{"servers":{"a":{"type":"streamableHttp","url":"https://example.com/mcp"}}}"#,
        r#"{"servers":{"a":{"transport":"streamableHttp","url":"https://example.com/mcp"}}}"#,
    ] {
        let cfg = parse(body, &e).unwrap_or_else(|e| panic!("{body}: {e}"));
        let __a = matches!(cfg[0].transport, McpTransport::Http { .. });
        assert!(__a, "{body}");
    }
    let body = r#"{"servers":{"echo":{"type":"stdio","command":"npx","args":["-y","srv"],"env":{"LIT":"v","REF":"${MY_VAR}"}}}}"#;
    let cfg = parse(body, &env(&[("MY_VAR", "resolved")])).expect("parse stdio server");
    let env = vec![
        ("LIT".into(), "v".into()),
        ("REF".into(), "resolved".into()),
    ];
    let want = McpTransport::Stdio {
        command: "npx".into(),
        args: vec!["-y".into(), "srv".into()],
        env,
    };
    assert_eq!(cfg[0].transport, want);
    let body = r#"{"servers":{"echo":{"type":"stdio","command":"srv"}}}"#;
    let cfg = parse(body, &e).expect("parse bare stdio server");
    let want = McpTransport::Stdio {
        command: "srv".into(),
        args: vec![],
        env: vec![],
    };
    assert_eq!(cfg[0].transport, want);
}
