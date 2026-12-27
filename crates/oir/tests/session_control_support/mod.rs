//! Shared mock HTTP response helpers for the session control e2e test.

pub(super) fn http_response(body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

pub(super) fn text_sse(text: &str) -> String {
    let chunks = [
        serde_json::json!({"choices":[{"delta":{"content":text},"finish_reason":null}],"usage":null}),
        serde_json::json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":null}),
        serde_json::json!({"choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}),
    ];
    let mut out = String::new();
    for c in chunks {
        out.push_str(&format!("data: {c}\n\n"));
    }
    out.push_str("data: [DONE]\n\n");
    out
}

pub(super) fn reply_for(body: &str) -> String {
    if body.contains("again") {
        text_sse("reply-two")
    } else if body.contains("queued hi") {
        text_sse("reply-queued")
    } else if body.contains("custom") {
        text_sse("reply-custom")
    } else {
        text_sse("reply-one")
    }
}
