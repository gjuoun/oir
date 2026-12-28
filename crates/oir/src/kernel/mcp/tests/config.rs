use super::*;

#[test]
fn mcp_wire_names() {
    assert_eq!(wire_name("echo", "echo"), "mcp__echo__echo");
    assert_eq!(parse_wire_name("mcp__echo__echo"), Some(("echo", "echo")));
    assert_eq!(
        parse_wire_name("mcp__my-server__a__b"),
        Some(("my-server", "a__b"))
    );
    assert_eq!(parse_wire_name("read"), None);
    assert_eq!(parse_wire_name("mcp__echo__"), None);
    assert_eq!(parse_wire_name("mcp____tool"), None);
}

#[test]
fn mcp_config_parse_http_only() {
    let cfg = parse(
        r#"{"servers":{
            "web":{"url":"http://127.0.0.1:8080/mcp","headers":{"X-Test":"literal"}}
        }}"#,
        &env(&[]),
    )
    .expect("parse http server");
    assert_eq!(
        cfg,
        vec![McpServerConfig {
            name: "web".into(),
            transport: McpTransport::Http {
                url: "http://127.0.0.1:8080/mcp".into(),
                headers: vec![("X-Test".into(), "literal".into())],
            },
        }]
    );

    // mcpServers is accepted as an alias for servers.
    let alias = parse(
        r#"{"mcpServers":{"a":{"url":"http://127.0.0.1:1/mcp"}}}"#,
        &env(&[]),
    )
    .expect("mcpServers alias");
    assert_eq!(alias.len(), 1);
    assert_eq!(alias[0].name, "a");

    // A bare `command` (no `type`) infers the stdio transport.
    let cfg = parse(
        r#"{"servers":{"echo":{"command":"python3","args":["srv.py"]}}}"#,
        &env(&[]),
    )
    .expect("parse inferred stdio server");
    assert_eq!(
        cfg,
        vec![McpServerConfig {
            name: "echo".into(),
            transport: McpTransport::Stdio {
                command: "python3".into(),
                args: vec!["srv.py".into()],
                env: vec![],
            },
        }]
    );
}

#[test]
fn mcp_config_env_ref_resolution() {
    let cfg = parse(
        r#"{"servers":{
            "b":{"url":"https://mcp.example/mcp","headers":{"Authorization":{"env":"API_KEY"}}}
        }}"#,
        &env(&[("API_KEY", "secret-1")]),
    )
    .expect("resolve env refs");
    assert_eq!(
        cfg[0].transport,
        McpTransport::Http {
            url: "https://mcp.example/mcp".into(),
            headers: vec![("Authorization".into(), "secret-1".into())],
        }
    );

    let err = parse(
        r#"{"servers":{"a":{"url":"https://mcp.example/mcp","headers":{"TOKEN":{"env":"MISSING_VAR"}}}}}"#,
        &env(&[]),
    )
    .unwrap_err();
    assert!(err.contains('a'), "{err}");
    assert!(err.contains("TOKEN"), "{err}");
    assert!(err.contains("MISSING_VAR"), "{err}");

    let keychain = parse(
        r#"{"servers":{"a":{"url":"https://mcp.example/mcp","headers":{"TOKEN":{"keychain":"tok"}}}}}"#,
        &env(&[]),
    )
    .unwrap_err();
    assert!(keychain.to_lowercase().contains("keychain"), "{keychain}");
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
            "keychain",
        ),
        (
            r#"{"servers":{"a":{"url":"http://example.com/mcp"}}}"#,
            "https",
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
            r#"{"servers":{"a":{"type":"stdio","command":"x","env":{"K":{"env":"MISSING_VAR"}}}}}"#,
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
    for (body, needle) in cases {
        let err = parse(body, &env(&[])).expect_err(body);
        assert!(
            err.to_lowercase().contains(&needle.to_lowercase()),
            "body {body}: expected {needle:?} in {err:?}"
        );
    }

    // Plain http is allowed for loopback hosts.
    for url in [
        "http://localhost:8080/mcp",
        "http://127.0.0.1:1/mcp",
        "http://127.2.3.4/mcp",
        "http://[::1]:9/mcp",
    ] {
        let body = format!(r#"{{"servers":{{"a":{{"url":"{url}"}}}}}}"#);
        parse(&body, &env(&[])).unwrap_or_else(|e| panic!("{url}: {e}"));
    }
}

#[test]
fn mcp_config_empty_value_is_no_servers() {
    // The config.json mcp key absent/empty parses to no servers.
    let cfg = parse(r"{}", &env(&[])).expect("empty value");
    assert_eq!(cfg, []);
    let cfg = parse(r#"{"mcpServers":{}}"#, &env(&[])).expect("empty servers");
    assert_eq!(cfg, []);
}

#[test]
fn mcp_config_transports() {
    // Legacy SSE via `type`, headers resolved like HTTP.
    let cfg = parse(
        r#"{"servers":{"legacy":{"type":"sse","url":"http://127.0.0.1:9/sse","headers":{"X-Test":"literal"}}}}"#,
        &env(&[]),
    )
    .expect("parse sse server");
    assert_eq!(
        cfg[0].transport,
        McpTransport::Sse {
            url: "http://127.0.0.1:9/sse".into(),
            headers: vec![("X-Test".into(), "literal".into())],
        }
    );
    // `transport` alias also selects SSE.
    let cfg = parse(
        r#"{"servers":{"legacy":{"transport":"sse","url":"https://example.com/sse"}}}"#,
        &env(&[]),
    )
    .expect("parse sse via transport alias");
    assert!(matches!(cfg[0].transport, McpTransport::Sse { .. }));

    // All http spellings (and no type at all) mean streamable HTTP.
    for body in [
        r#"{"servers":{"a":{"url":"https://example.com/mcp"}}}"#,
        r#"{"servers":{"a":{"type":"http","url":"https://example.com/mcp"}}}"#,
        r#"{"servers":{"a":{"type":"streamable-http","url":"https://example.com/mcp"}}}"#,
        r#"{"servers":{"a":{"type":"streamableHttp","url":"https://example.com/mcp"}}}"#,
        r#"{"servers":{"a":{"transport":"streamableHttp","url":"https://example.com/mcp"}}}"#,
    ] {
        let cfg = parse(body, &env(&[])).unwrap_or_else(|e| panic!("{body}: {e}"));
        assert!(
            matches!(cfg[0].transport, McpTransport::Http { .. }),
            "{body}"
        );
    }

    // stdio: explicit type, args, literal + env-ref env values.
    let cfg = parse(
        r#"{"servers":{"echo":{"type":"stdio","command":"npx","args":["-y","srv"],"env":{"LIT":"v","REF":{"env":"MY_VAR"}}}}}"#,
        &env(&[("MY_VAR", "resolved")]),
    )
    .expect("parse stdio server");
    assert_eq!(
        cfg[0].transport,
        McpTransport::Stdio {
            command: "npx".into(),
            args: vec!["-y".into(), "srv".into()],
            env: vec![
                ("LIT".into(), "v".into()),
                ("REF".into(), "resolved".into()),
            ],
        }
    );
    // stdio args/env default to empty when omitted.
    let cfg = parse(
        r#"{"servers":{"echo":{"type":"stdio","command":"srv"}}}"#,
        &env(&[]),
    )
    .expect("parse bare stdio server");
    assert_eq!(
        cfg[0].transport,
        McpTransport::Stdio {
            command: "srv".into(),
            args: vec![],
            env: vec![],
        }
    );
}
