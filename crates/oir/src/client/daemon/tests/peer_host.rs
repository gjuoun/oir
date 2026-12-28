//! DaemonOirHost: a type-oir peer turn runs a real session turn in the
//! daemon (template model override applied, usage reported external).

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::super::peer_host::DaemonOirHost;
use super::super::shared::Shared;
use super::super::test_support::TempTree;
use crate::kernel::config::CliOverrides;
use crate::kernel::peer::{OirHost, OirTurnRequest};
use crate::kernel::store::SessionOptions;

fn read_body(stream: &mut TcpStream) -> String {
    let mut buf = [0u8; 8192];
    let mut seen = Vec::new();
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                seen.extend_from_slice(&buf[..n]);
                if let Some(pos) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&seen[..pos]).to_ascii_lowercase();
                    let len = headers
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if seen.len() - (pos + 4) >= len {
                        break;
                    }
                }
            }
        }
    }
    String::from_utf8_lossy(&seen).into_owned()
}

/// Minimal SSE server: one text reply per request, recording bodies.
fn mock_sse(text: &str) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let text = text.to_owned();
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&bodies);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let body = read_body(&mut stream);
            seen.lock().expect("bodies").push(body);
            let c1 = serde_json::json!({
                "id": "t", "model": "m/two",
                "choices": [{"delta": {"role": "assistant", "content": text.as_str()}, "finish_reason": null}],
                "usage": null
            });
            let c2 = serde_json::json!({
                "id": "t", "model": "m/two",
                "choices": [{"delta": {}, "finish_reason": "stop"}], "usage": null
            });
            let c3 = serde_json::json!({
                "id": "t", "model": "m/two", "choices": [],
                "usage": {"prompt_tokens": 3, "completion_tokens": 2}
            });
            let out = format!("data: {c1}\n\ndata: {c2}\n\ndata: {c3}\n\ndata: [DONE]\n\n");
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                out.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(out.as_bytes());
            let _ = stream.flush();
        }
    });
    (port, bodies)
}

#[tokio::test]
async fn oir_peer_turn_runs_with_model_override() {
    let tree = TempTree::new("oir-peer-host", "turn");
    let (port, bodies) = mock_sse("peer answer");
    let cfg = serde_json::json!({
        "model": "m/one",
        "effort": "medium",
        "experimental_layerfs": true,
        "providers": {"p": {"api": "openai-compatible", "base_url": format!("http://127.0.0.1:{port}/v1"), "api_key": "k"}},
        "models": {"m/one": {"provider": "p"}, "m/two": {"provider": "p", "reasoning": true}}
    });
    std::fs::write(tree.cfg().join("config.json"), cfg.to_string()).expect("config");
    let peers = tree.cfg().join("peers");
    std::fs::create_dir_all(&peers).expect("peers dir");
    std::fs::write(
        peers.join("deep.md"),
        "---\ntype: oir\ndescription: deep\n---\nrole\n",
    )
    .expect("peer template");
    let env = BTreeMap::from([
        (
            "OIR_CONFIG_DIR".to_owned(),
            tree.cfg().display().to_string(),
        ),
        ("HOME".to_owned(), tree.home().display().to_string()),
    ]);
    let shared = Arc::new(Shared::default());
    let base = shared
        .config(tree.work(), &CliOverrides::default(), &env)
        .expect("config");
    if let Some(parent) = base.db.parent() {
        std::fs::create_dir_all(parent).expect("db dir");
    }
    let mut store = shared.store(&base).expect("store");
    store
        .create_session(
            &tree.work().to_string_lossy(),
            SessionOptions {
                id: Some("s_peer1".to_owned()),
                agent: "peer:deep".to_owned(),
                title: "peer deep".to_owned(),
                ..SessionOptions::default()
            },
        )
        .expect("peer session");
    let host = DaemonOirHost::with_env(Arc::clone(&shared), env);
    let request = OirTurnRequest {
        cwd: tree.work().to_path_buf(),
        session_id: "s_peer1".to_owned(),
        model: Some("m/two".to_owned()),
        effort: None,
        prompt: "you review diffs\n\ndo the review".to_owned(),
    };
    let outcome = host
        .run_turn(request, CancellationToken::new())
        .await
        .expect("peer turn");
    assert_eq!(outcome.status, "completed");
    assert_eq!(outcome.report, "peer answer");
    assert_eq!(outcome.session_id, "s_peer1");
    assert_eq!(outcome.usage["external"], true);
    assert_eq!(outcome.usage["output_tokens"], 2);
    assert_eq!(outcome.transcript.len(), 2);
    {
        let bodies = bodies.lock().expect("bodies");
        assert_eq!(bodies.len(), 1);
        let body = &bodies[0];
        assert!(body.contains("\"model\":\"m/two\""), "{body}");
        // A type: oir peer never sees peer_* tools (no recursive peers),
        // while its subagent tools stay available.
        assert!(body.contains("agent_prompt"), "{body}");
        for hidden in ["peer_prompt", "peer_steer", "peer_kill", "<layerfs>"] {
            assert!(!body.contains(hidden), "{hidden} leaked: {body}");
        }
    }
    // Request effort None (template omitted it): the config's global effort
    // applies; a template effort override wins on the next turn.
    let second = OirTurnRequest {
        cwd: tree.work().to_path_buf(),
        session_id: "s_peer1".to_owned(),
        model: Some("m/two".to_owned()),
        effort: Some("low".to_owned()),
        prompt: "second round".to_owned(),
    };
    host.run_turn(second, CancellationToken::new())
        .await
        .expect("second peer turn");
    {
        let bodies = bodies.lock().expect("bodies");
        assert_eq!(bodies.len(), 2);
        assert!(
            bodies[0].contains("\"reasoning_effort\":\"medium\""),
            "{}",
            bodies[0]
        );
        assert!(
            bodies[1].contains("\"reasoning_effort\":\"low\""),
            "{}",
            bodies[1]
        );
    }
    let events = store.head_path("s_peer1").expect("events");
    assert!(events.iter().any(|e| e.kind == "assistant"), "{events:?}");
    assert!(!host.steer("s_peer1", "late").expect("steer"));
}
#[test]
#[allow(clippy::similar_names)]
fn bundle_cache_distinguishes_cleared_peer_templates() {
    let tree = TempTree::new("oir-peer-bundle", "key");
    let cfg = serde_json::json!({
        "model": "m/one",
        "providers": {"p": {"api": "openai-compatible", "base_url": "http://127.0.0.1:1/v1", "api_key": "k"}},
        "models": {"m/one": {"provider": "p"}}
    });
    std::fs::write(tree.cfg().join("config.json"), cfg.to_string()).expect("config");
    let peers = tree.cfg().join("peers");
    std::fs::create_dir_all(&peers).expect("peers dir");
    std::fs::write(
        peers.join("deep.md"),
        "---\ntype: oir\ndescription: deep\n---\nrole\n",
    )
    .expect("peer template");
    let env = BTreeMap::from([
        (
            "OIR_CONFIG_DIR".to_owned(),
            tree.cfg().display().to_string(),
        ),
        ("HOME".to_owned(), tree.home().display().to_string()),
    ]);
    let shared = Shared::default();
    let with_peers = shared
        .config(tree.work(), &CliOverrides::default(), &env)
        .expect("config");
    assert_eq!(with_peers.peer_templates.len(), 1);
    let mut cleared = (*with_peers).clone();
    cleared.clear_peer_surface();
    // Parent turn caches first: the peer session's bundle must still be
    // distinct (no peer_* tools in its root system prompt).
    let parent = shared.bundle(&with_peers, &env);
    let parent_sys = parent.root_system.clone().unwrap_or_else(|| "".into());
    assert!(parent_sys.contains("peer_prompt"), "parent has peer tools");
    let peer = shared.bundle(&cleared, &env);
    let peer_sys = peer.root_system.clone().unwrap_or_else(|| "".into());
    assert!(
        !peer_sys.contains("peer_prompt"),
        "peer must not see peer tools"
    );
    // And the reverse order: a peer bundle built first must not pollute
    // the parent session's cached bundle.
    let shared2 = Shared::default();
    let peer2 = shared2.bundle(&cleared, &env);
    assert!(
        !peer2
            .root_system
            .clone()
            .unwrap_or_else(|| "".into())
            .contains("peer_prompt")
    );
    let parent2 = shared2.bundle(&with_peers, &env);
    assert!(
        parent2
            .root_system
            .clone()
            .unwrap_or_else(|| "".into())
            .contains("peer_prompt")
    );
}

#[test]
fn cleared_peer_config_hides_layerfs_section() {
    let tree = TempTree::new("oir-peer-layerfs", "key");
    let cfg = serde_json::json!({
        "model": "m/one",
        "experimental_layerfs": true,
        "providers": {"p": {"api": "openai-compatible", "base_url": "http://127.0.0.1:1/v1", "api_key": "k"}},
        "models": {"m/one": {"provider": "p"}}
    });
    std::fs::write(tree.cfg().join("config.json"), cfg.to_string()).expect("config");
    let env = BTreeMap::from([
        (
            "OIR_CONFIG_DIR".to_owned(),
            tree.cfg().display().to_string(),
        ),
        ("HOME".to_owned(), tree.home().display().to_string()),
    ]);
    let shared = Shared::default();
    let parent_cfg = shared
        .config(tree.work(), &CliOverrides::default(), &env)
        .expect("config");
    assert!(parent_cfg.experimental_layerfs);
    assert!(
        crate::kernel::turn::layerfs_config_section(&parent_cfg, &env, "s1").is_some(),
        "the main session renders the <layerfs> section"
    );
    let mut peer_cfg = (*parent_cfg).clone();
    peer_cfg.clear_peer_surface();
    assert!(!peer_cfg.experimental_layerfs);
    assert!(
        crate::kernel::turn::layerfs_config_section(&peer_cfg, &env, "s1").is_none(),
        "a type: oir peer never gets the <layerfs> section"
    );
    // Parent first (no prebuilt root prompt); the peer still gets its own
    // prebuilt root prompt without the section.
    assert!(shared.bundle(&parent_cfg, &env).root_system.is_none());
    let peer = shared.bundle(&peer_cfg, &env);
    let peer_sys = peer.root_system.clone().unwrap_or_default();
    assert!(!peer_sys.contains("<layerfs>"), "{peer_sys}");
}
