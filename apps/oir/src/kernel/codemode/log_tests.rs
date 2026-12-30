//! Output checks for log(..) XML blocks, return, and the silent
//! console.log fallback through execute.

use tokio_util::sync::CancellationToken;

use super::{Limits, execute, no_tool_calls, unavailable_agent};

#[tokio::test]
async fn codemode_script_log_and_return() {
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let no_calls = no_tool_calls();
    let out = execute(
        "console.log(\"plain\", {a:1}); log({ note: \"note\", n: 3, nested: { ok: true }, items: [1, \"a<b\"] }); return \"value\";",
        "default",
        "[]",
        &limits,
        &cancel,
        no_calls.clone(),
        unavailable_agent(),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(!out.content.contains("KiB"), "footer: {}", out.content);
    for needle in [
        "<note>note</note>",
        "<n>3</n>",
        "<nested><ok>true</ok></nested>",
        "<items><item>1</item><item>a&lt;b</item></items>",
        "<log>value</log>",
        "\nplain {\"a\":1}",
    ] {
        assert!(
            out.content.contains(needle),
            "missing {needle:?} in {}",
            out.content
        );
    }

    let boom_calls = no_tool_calls();
    let boom = execute(
        "throw new Error(\"boom\")",
        "default",
        "[]",
        &limits,
        &cancel,
        boom_calls.clone(),
        unavailable_agent(),
    )
    .await;
    assert!(boom.is_error, "{}", boom.content);
    assert!(boom.content.contains("boom"), "{}", boom.content);
}
