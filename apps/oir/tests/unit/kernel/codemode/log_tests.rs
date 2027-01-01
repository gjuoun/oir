//! Output checks for log(..) XML blocks, return, and the silent
//! console.log fallback through execute.
use super::tests::run;
use super::{no_tool_calls, unavailable_agent};
#[tokio::test]
async fn codemode_script_log_and_return() {
    let __t0 = &[
        "<note>note</note>",
        "<n>3</n>",
        "<nested><ok>true</ok></nested>",
        "<items><item>1</item><item>a&lt;b</item></items>",
        "<log>value</log>",
        "\nplain {\"a\":1}",
    ];
    let __t1 = "console.log(\"plain\", {a:1}); log({ note: \"note\", n: 3, nested: { ok: true }, items: [1, \"a<b\"] }); return \"value\";";
    let cases: [(&str, &str, bool, &[&str]); 2] = [
        ("log+return", __t1, false, __t0),
        ("throw", "throw new Error(\"boom\")", true, &["boom"]),
    ];
    for (case, script, is_error, needles) in cases {
        let out = run(script, "[]", no_tool_calls(), unavailable_agent()).await;
        assert_eq!(out.is_error, is_error, "{case}: {}", out.content);
        if !is_error {
            let __a = !out.content.contains("KiB");
            assert!(__a, "{case} footer: {}", out.content);
        }
        for needle in needles {
            let __a = out.content.contains(needle);
            assert!(__a, "{case} missing {needle:?} in {}", out.content);
        }
    }
}
