//! media_read model half (OIR-108): the intercepted codemode
//! tools.media_read call asks a fresh model request with the loaded image
//! and returns the model's text answer as the tool result.

use std::sync::Arc;

use crate::kernel::catalog::ModelSpec;

use super::*;

/// The question sent with the image when the call carries no query.
const DEFAULT_QUERY: &str = "Describe this image.";

/// The model for one media_read request: the configured `image` spec,
/// else the session model.
fn media_model(
    media_read: &std::collections::BTreeMap<String, ModelSpec>,
    opts: &StreamOptions,
) -> Option<ModelSpec> {
    media_read
        .get("image")
        .cloned()
        .or_else(|| opts.spec.clone())
}

/// Turns the dispatched media_read data half (image block or error) into
/// the final string answer: errors pass through; an image runs one fresh
/// model request (user message = image block + query text).
pub(super) async fn answer(
    read: dispatch::ToolResultPayload,
    input: &Value,
    params: &TurnParams,
    opts: &StreamOptions,
    cancel: &CancellationToken,
) -> ToolOutput {
    if read.is_error {
        return ToolOutput::err(read.content);
    }
    let Some(image) = read.images.into_iter().next() else {
        // Omitted-image text (already an error from the data half).
        return ToolOutput::err(read.content);
    };
    let Some(spec) = media_model(&params.media_read, opts) else {
        return ToolOutput::err("no model configured for media_read image requests".to_owned());
    };
    if !spec.caps.accepts_image() {
        return ToolOutput::err(format!("model {} does not accept image input", spec.id));
    }
    let query = input
        .get("query")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .unwrap_or(DEFAULT_QUERY);
    let messages = json!([{
        "role": "user",
        "content": [
            {"type": "image", "source": {
                "type": "base64",
                "media_type": image.media_type,
                "data": image.data,
            }},
            {"type": "text", "text": query},
        ]
    }]);
    let req = Request {
        model: spec.id.clone(),
        system: None,
        messages,
        tools: Arc::new(Vec::new()),
        max_tokens: 1024,
    };
    // The session api_key override belongs to the session spec; a media
    // model on another provider resolves its own credential.
    let same_model = opts.spec.as_ref().is_some_and(|s| s.id == spec.id);
    let mut call_opts = opts.clone();
    if !same_model {
        call_opts.api_key = None;
    }
    call_opts.spec = Some(spec);
    match stream_with(&req, |_| {}, cancel, &call_opts).await {
        Ok(result) if result.text.trim().is_empty() => {
            ToolOutput::err("media_read model request returned an empty answer".to_owned())
        }
        Ok(result) => ToolOutput::ok(result.text),
        Err(err) => ToolOutput::err(format!("media_read model request failed: {err}")),
    }
}
