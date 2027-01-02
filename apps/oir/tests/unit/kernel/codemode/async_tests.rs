use super::tests::{exec_agent, exec_timeout, run, tool_def};
use super::{AgentHook, ToolHook, no_tool_calls, unavailable_agent};
use crate::tools::ToolOutput;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
async fn run_agent(script: &str, hook: AgentHook) -> ToolOutput {
    run(script, &[], no_tool_calls(), hook).await
}
#[tokio::test]
async fn codemode_async_cases() {
    let active = Rc::new(Cell::new(0i32));
    let max = Rc::new(Cell::new(0i32));
    let hook: AgentHook = {
        let active = active.clone();
        let max = max.clone();
        Rc::new(move |_name: &str, input: &Value| {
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
    let script = "const rs = await Promise.all([1,2,3].map(n => tools.agent_prompt({ task: 't', n }))); return rs.join(',');";
    let out = run_agent(script, hook).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("r1,r2,r3"), "{}", out.content);
    assert_eq!(max.get(), 3, "three agent promises ran concurrently");
    // OIR-114: a failed tool call resolves to `error: ...`, never rejects,
    // so Promise.all keeps the successful sibling and the script finishes.
    let hook: AgentHook = Rc::new(|_name: &str, input: &Value| {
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
    let script = "const rs = await Promise.all([tools.agent_prompt({ task: 'good' }), tools.agent_prompt({ task: 'bad' })]); return rs.join('|');";
    let out = run_agent(script, hook).await;
    assert!(!out.is_error, "{}", out.content);
    let __a = out
        .content
        .contains("ok-good|error: agent gate blocked: nope");
    assert!(__a, "{}", out.content);
    let hook: AgentHook = Rc::new(|_name: &str, _input: &Value| {
        Box::pin(async {
            tokio::time::sleep(Duration::from_millis(150)).await;
            ToolOutput::ok("slow-child-done")
        })
    });
    let __a0 = "return await tools.agent_prompt({ task: 'slow' });";
    let out = exec_agent(__a0, 50, hook).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("slow-child-done"), "{}", out.content);
    let started = Instant::now();
    let out = exec_timeout("while (true) {}", 50).await;
    let elapsed = started.elapsed();
    assert!(out.is_error, "{}", out.content);
    let __a = out.content.contains("timed out after 50 ms");
    assert!(__a, "{}", out.content);
    assert!(elapsed < Duration::from_secs(2), "elapsed {elapsed:?}");
    let defs = vec![
        tool_def("read", "Read a file", json!({"type": "object"})),
        tool_def("mcp__echo__echo", "Echo", json!({"type": "object"})),
    ];
    let script =
        "return api.get(\"read\").includes(\"read\") && api.get(\"mcp__echo__echo\").length > 0;";
    let out = run(script, &defs, no_tool_calls(), unavailable_agent()).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(out.content, "<log>true</log>", "{}", out.content);
    let seen: Rc<RefCell<Option<Value>>> = Rc::new(RefCell::new(None));
    let hook: ToolHook = {
        let seen = seen.clone();
        Rc::new(move |name: &str, input: &Value| {
            *seen.borrow_mut() = Some(input.clone());
            let name = name.to_owned();
            Box::pin(async move { ToolOutput::ok(format!("ran {name}")) })
        })
    };
    let defs = vec![
        tool_def(
            "read",
            "Read a file",
            json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
        ),
        tool_def(
            "write",
            "Write a file",
            json!({"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"}},"required":["path","content"]}),
        ),
    ];
    let __a0 = "return await tools.read(\"a.txt\");";
    let out = run(__a0, &defs, hook, unavailable_agent()).await;
    assert!(!out.is_error, "{}", out.content);
    let __a = out.content.contains("<log>ran read</log>");
    assert!(__a, "{}", out.content);
    assert_eq!(seen.borrow().clone(), Some(json!({"path": "a.txt"})));
    *seen.borrow_mut() = None;
    let seen2 = seen.clone();
    let hook: ToolHook = Rc::new(move |_name: &str, input: &Value| {
        *seen2.borrow_mut() = Some(input.clone());
        Box::pin(async { ToolOutput::ok("ran") })
    });
    let out = run(
        "return await tools.write(\"file.txt\");",
        &defs,
        hook,
        unavailable_agent(),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(
        out.content,
        "<log>error: write expects an object like {\"path\": ...}; got string</log>"
    );
    assert_eq!(
        seen.borrow().clone(),
        None,
        "failed shape never reaches hook"
    );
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
    let __a = first.is_some() && second.is_some();
    assert!(__a, "warm pool must serve two takes");
    if let (Some(a), Some(b)) = (first, second) {
        let __a = !Rc::ptr_eq(&a.slot, &b.slot);
        assert!(__a, "two takes must be distinct sandboxes");
    }
    // OIR-108 rollback: every call resolves to a plain string; the
    // image-bearing surface (inspect/__surfaceReturn/__host_image) and the
    // images field are gone.
    for (script, needles, last_line) in [
        (
            "return [typeof inspect, typeof __surfaceReturn, typeof __host_image].join(',');",
            ["<log>undefined,undefined,undefined</log>"],
            Some("<log>undefined,undefined,undefined</log>"),
        ),
        (
            "return { text: 'hi', images: [{ media_type: 'image/png', data: 'AAAA' }] };",
            ["hi"],
            None,
        ),
    ] {
        let out = run(script, &[], no_tool_calls(), unavailable_agent()).await;
        assert!(!out.is_error, "{script}: {}", out.content);
        let __a = out.images.is_empty();
        assert!(__a, "{script}: no image surface: {}", out.content);
        if let Some(last) = last_line {
            assert_eq!(out.content.lines().last(), Some(last), "{script}");
        }
        for needle in needles {
            let __a = out.content.contains(needle);
            assert!(__a, "{script} missing {needle:?}: {}", out.content);
        }
    }
}
