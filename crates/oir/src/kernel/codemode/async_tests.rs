use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{AgentHook, Limits, ToolHook, execute, no_tool_calls, unavailable_agent};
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
        "default",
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
async fn codemode_async_agent_error_returns_string_in_promise_all() {
    // OIR-114: a failed tool call resolves to `error: ...`, never rejects,
    // so Promise.all keeps the successful sibling and the script finishes.
    let hook: AgentHook = Rc::new(|input: &Value| {
        let task = input
            .get("task")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        Box::pin(async move {
            if task == "bad" {
                ToolOutput::err("agent gate blocked: nope")
            } else {
                ToolOutput::ok(format!("ok-{task}"))
            }
        })
    });
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let out = execute(
        "const rs = await Promise.all([tools.agent({ task: 'good' }), tools.agent({ task: 'bad' })]); return rs.join('|');",
        "default",
        "[]",
        &limits,
        &cancel,
        no_tool_calls(),
        hook,
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(
        out.content
            .contains("ok-good|error: agent gate blocked: nope"),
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
        "default",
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
        "default",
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
        "default",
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
        "default",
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
async fn codemode_bare_string_argument_reaches_tool_as_object() {
    let seen: Rc<RefCell<Option<Value>>> = Rc::new(RefCell::new(None));
    let hook: ToolHook = {
        let seen = seen.clone();
        Rc::new(move |name: &str, input: &Value| {
            *seen.borrow_mut() = Some(input.clone());
            let name = name.to_owned();
            Box::pin(async move { ToolOutput::ok(format!("ran {name}")) })
        })
    };
    let tools_json = r#"[{"name":"read","description":"Read a file","input_schema":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}}]"#;
    let out = execute(
        "return await tools.read(\"a.txt\");",
        "default",
        tools_json,
        &Limits::default(),
        &CancellationToken::new(),
        hook,
        unavailable_agent(),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("→ ran read"), "{}", out.content);
    assert_eq!(seen.borrow().clone(), Some(json!({"path": "a.txt"})));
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
async fn codemode_results_are_strings_and_image_surface_is_gone() {
    // OIR-108 rollback: every call resolves to a plain string; the
    // image-bearing surface (inspect/__surfaceReturn/__host_image) and the
    // images field are gone.
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let out = execute(
        "return [typeof inspect, typeof __surfaceReturn, typeof __host_image].join(',');",
        "default",
        "[]",
        &limits,
        &cancel,
        no_tool_calls(),
        unavailable_agent(),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(
        out.content.lines().last(),
        Some("\u{2192} undefined,undefined,undefined")
    );
    assert!(out.images.is_empty(), "no image surface: {}", out.content);

    // An image-bearing return value is just a value: text-serialized, no
    // images on the result.
    let out = execute(
        "return { text: 'hi', images: [{ media_type: 'image/png', data: 'AAAA' }] };",
        "default",
        "[]",
        &limits,
        &cancel,
        no_tool_calls(),
        unavailable_agent(),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.images.is_empty(), "{}", out.content);
    assert!(out.content.contains("hi"), "{}", out.content);
}
