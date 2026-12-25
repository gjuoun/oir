use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::{AgentHook, Limits, execute, no_tool_calls, unavailable_agent};
use crate::tools::ToolOutput;

fn no_agent() -> AgentHook {
    Rc::new(|_input: &Value| Box::pin(async { ToolOutput::err("agent not expected") }))
}

#[tokio::test]
async fn codemode_async_promise_all_concurrent_in_order() {
    let active = Rc::new(Cell::new(0i32));
    let max = Rc::new(Cell::new(0i32));
    let hook: AgentHook = {
        let active = active.clone();
        let max = max.clone();
        Rc::new(move |input: &Value| {
            let active = active.clone();
            let max = max.clone();
            let n = input.get("n").and_then(Value::as_i64).unwrap_or(0);
            Box::pin(async move {
                active.set(active.get() + 1);
                if active.get() > max.get() {
                    max.set(active.get());
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
                active.set(active.get() - 1);
                ToolOutput::ok(format!("r{n}"))
            })
        })
    };
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let out = execute(
        "const rs = await Promise.all([1,2,3].map(n => tools.agent({ task: 't', n }))); return rs.join(',');",
        "[]",
        &limits,
        &cancel,
        no_tool_calls(),
        hook,
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("r1,r2,r3"), "{}", out.content);
    assert_eq!(max.get(), 3, "three agent promises ran concurrently");
}

#[tokio::test]
async fn codemode_async_agent_error_rejects_and_catches() {
    let hook: AgentHook =
        Rc::new(|_input: &Value| Box::pin(async { ToolOutput::err("agent gate blocked: nope") }));
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let out = execute(
        "try { await tools.agent({ task: 'x' }); return 'no-error'; } catch (e) { return 'caught:' + e.message; }",
        "[]",
        &limits,
        &cancel,
        no_tool_calls(),
        hook,
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(
        out.content.contains("caught:agent gate blocked: nope"),
        "{}",
        out.content
    );
}

#[tokio::test]
async fn codemode_async_deadline_defers_for_slow_agent() {
    let hook: AgentHook = Rc::new(|_input: &Value| {
        Box::pin(async {
            tokio::time::sleep(Duration::from_millis(150)).await;
            ToolOutput::ok("slow-child-done")
        })
    });
    let limits = Limits {
        memory_limit_bytes: super::DEFAULT_MEMORY_LIMIT_BYTES,
        timeout_ms: Some(50),
    };
    let cancel = CancellationToken::new();
    let out = execute(
        "return await tools.agent({ task: 'slow' });",
        "[]",
        &limits,
        &cancel,
        no_tool_calls(),
        hook,
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("slow-child-done"), "{}", out.content);
}

#[tokio::test]
async fn codemode_async_cpu_spin_still_times_out() {
    let limits = Limits {
        memory_limit_bytes: super::DEFAULT_MEMORY_LIMIT_BYTES,
        timeout_ms: Some(50),
    };
    let cancel = CancellationToken::new();
    let started = Instant::now();
    let out = execute(
        "while (true) {}",
        "[]",
        &limits,
        &cancel,
        no_tool_calls(),
        no_agent(),
    )
    .await;
    let elapsed = started.elapsed();
    assert!(out.is_error, "{}", out.content);
    assert!(
        out.content.contains("timed out after 50 ms"),
        "{}",
        out.content
    );
    assert!(elapsed < Duration::from_secs(2), "elapsed {elapsed:?}");
}

#[tokio::test]
async fn codemode_async_tools_call_agent_uses_bridge() {
    let hook: AgentHook = Rc::new(|input: &Value| {
        let task = input
            .get("task")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        Box::pin(async move { ToolOutput::ok(format!("via-call:{task}")) })
    });
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let out = execute(
        "const a = await tools.call('agent', { task: 'hello' }); const b = await tools.agent({ task: 'world' }); return a + '|' + b;",
        "[]",
        &limits,
        &cancel,
        no_tool_calls(),
        hook,
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(
        out.content.contains("via-call:hello|via-call:world"),
        "{}",
        out.content
    );
}

#[tokio::test]
async fn all_tools_reflects_injected_set() {
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let tools_json = r#"[{"name":"read","description":"Read a file"},{"name":"mcp__echo__echo","description":"Echo"}]"#;
    let out = execute(
        "return ALL_TOOLS.length + ':' + ALL_TOOLS.map(t => t.name).join(',');",
        tools_json,
        &limits,
        &cancel,
        no_tool_calls(),
        unavailable_agent(),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(
        out.content.contains("→ 2:read,mcp__echo__echo"),
        "{}",
        out.content
    );
}

#[tokio::test]
async fn warm_pool_serves_two_distinct_sandboxes() {
    // The pool is per-thread; libtest gives each test its own thread, but
    // drain first so an earlier test on this thread cannot leak into ours.
    while super::sandbox::take_warm().is_some() {}
    assert!(super::warm().await.is_ok(), "warm must fill the pool");
    // Idempotent: already full, so this fills nothing and drops nothing.
    assert!(super::warm().await.is_ok(), "second warm must be a no-op");
    let first = super::sandbox::take_warm();
    let second = super::sandbox::take_warm();
    let third = super::sandbox::take_warm();
    assert!(third.is_none(), "pool holds exactly WARM_POOL sandboxes");
    assert!(
        first.is_some() && second.is_some(),
        "warm pool must serve two takes"
    );
    if let (Some(a), Some(b)) = (first, second) {
        assert!(
            !Rc::ptr_eq(&a.slot, &b.slot),
            "two takes must be distinct sandboxes"
        );
    }
}

#[tokio::test]
async fn codemode_return_image_bearer_surfaces_images() {
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let cases: [(&str, usize, &str); 3] = [
        (
            "return { text: 'hi', images: [{ media_type: 'image/png', data: 'AAAA' }] };",
            1,
            "hi",
        ),
        ("return 'plain';", 0, "plain"),
        (
            "return [{ media_type: 'image/jpeg', data: 'BBBB' }];",
            1,
            "",
        ),
    ];
    for (script, want_images, needle) in cases {
        let out = execute(
            script,
            "[]",
            &limits,
            &cancel,
            no_tool_calls(),
            unavailable_agent(),
        )
        .await;
        assert!(!out.is_error, "{script}: {}", out.content);
        assert_eq!(out.images.len(), want_images, "{script}: {}", out.content);
        assert!(out.content.contains(needle), "{script}: {}", out.content);
        assert!(!out.content.contains("AAAA"), "{script}: {}", out.content);
    }
    let out = execute(
        "return { text: 'hi', images: [{ media_type: 'image/png', data: 'AAAA' }] };",
        "[]",
        &limits,
        &cancel,
        no_tool_calls(),
        unavailable_agent(),
    )
    .await;
    assert_eq!(out.images[0].media_type, "image/png");
    assert_eq!(out.images[0].data, "AAAA");
}

#[tokio::test]
async fn codemode_inspect_surfaces_images_and_noops_otherwise() {
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let out = execute(
        "inspect({ text: 'seen', images: [{ media_type: 'image/jpeg', data: 'BBBB' }] }); inspect({ a: 1 }); return 'done';",
        "[]",
        &limits,
        &cancel,
        no_tool_calls(),
        unavailable_agent(),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(out.images.len(), 1, "{}", out.content);
    assert_eq!(out.images[0].media_type, "image/jpeg");
    assert!(out.content.contains("seen"), "{}", out.content);
    assert!(out.content.contains("done"), "{}", out.content);
    assert!(!out.content.contains("BBBB"), "{}", out.content);
}

#[tokio::test]
async fn codemode_error_keeps_surfaced_images() {
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let out = execute(
        "inspect({ text: 'seen', images: [{ media_type: 'image/png', data: 'CCCC' }] }); throw new Error('boom');",
        "[]",
        &limits,
        &cancel,
        no_tool_calls(),
        unavailable_agent(),
    )
    .await;
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains("boom"), "{}", out.content);
    assert_eq!(out.images.len(), 1, "{}", out.content);
    assert_eq!(out.images[0].data, "CCCC");
}
