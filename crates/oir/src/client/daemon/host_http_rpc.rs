//! JSON-RPC 2.0 handling for the daemon loopback HTTP MCP endpoint:
//! initialize, tools/list, tools/call, notifications and unknown methods.

use std::sync::Arc;

use serde_json::{Value, json};

use super::host_http::{HttpResponse, SESSION_ID};
use super::host_tool;
use super::proto::VERSION;
use super::shared::Shared;

/// Handles one request body (single JSON-RPC message or batch array).
pub(super) async fn respond(body: &Value, shared: &Arc<Shared>, token: &str) -> HttpResponse {
    let messages: Vec<&Value> = match body {
        Value::Array(items) => items.iter().collect(),
        other => vec![other],
    };
    let mut replies = Vec::new();
    for message in messages {
        if let Some(reply) = handle_message(message, shared, token).await {
            replies.push(reply);
        }
    }
    if replies.is_empty() {
        return HttpResponse::empty(202, "Accepted").header("Mcp-Session-Id", SESSION_ID);
    }
    let payload = if body.is_array() {
        Value::Array(replies)
    } else {
        replies.into_iter().next().unwrap_or(Value::Null)
    };
    HttpResponse::json(200, "OK", &payload).header("Mcp-Session-Id", SESSION_ID)
}

/// Handles one JSON-RPC message; notifications (no id) get no reply.
async fn handle_message(message: &Value, shared: &Arc<Shared>, token: &str) -> Option<Value> {
    let id = message.get("id").cloned()?;
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let reply = match method {
        "initialize" => {
            let version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2025-11-25");
            ok(
                &id,
                &json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "oir", "version": VERSION },
                }),
            )
        }
        "tools/list" => match host_tool::handle_tools(shared, token) {
            Ok(tools) => ok(&id, &json!({ "tools": tools })),
            Err(message) => error(&id, -32603, &message),
        },
        "tools/call" => call_tool(&id, &params, shared, token).await,
        // server/discover (agy's pre-initialize probe), ping and unknown
        // methods: answer an empty result so the harness keeps going.
        _ => ok(&id, &json!({})),
    };
    Some(reply)
}

async fn call_tool(id: &Value, params: &Value, shared: &Arc<Shared>, token: &str) -> Value {
    let Some(tool) = params.get("name").and_then(Value::as_str) else {
        return error(id, -32602, "tools/call requires a name");
    };
    let input = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    match host_tool::handle_tool(shared, token, tool, &input).await {
        Ok(body) => ok(
            id,
            &json!({
                "content": [{ "type": "text", "text": body }],
                "isError": false,
            }),
        ),
        Err(message) => ok(
            id,
            &json!({
                "content": [{ "type": "text", "text": message }],
                "isError": true,
            }),
        ),
    }
}

fn ok(id: &Value, result: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
}
