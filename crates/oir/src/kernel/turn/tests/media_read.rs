fn request_json(request: &str) -> serde_json::Value {
    let body = request
        .split("\r\n\r\n")
        .nth(1)
        .unwrap_or(request)
        .trim_start();
    serde_json::from_str(body).expect("request json")
}
use super::*;
use crate::kernel::catalog::InputModality;

fn png_bytes() -> Vec<u8> {
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        2,
        1,
        image::Rgb([200, 30, 30]),
    ));
    let mut buf = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .expect("encode png");
    buf
}

fn vision_opts(base: String) -> StreamOptions {
    let mut opts = opts_for(base);
    let mut spec = opts.spec.clone().expect("session spec");
    spec.caps.input = vec![InputModality::Text, InputModality::Image];
    opts.spec = Some(spec);
    opts
}

fn tool_result(store: &Store, sid: &str) -> serde_json::Value {
    let events = store.head_path(sid).expect("head path");
    events
        .iter()
        .filter(|e| e.kind == kind::TOOL_RESULT)
        .find_map(|e| serde_json::from_str(&e.payload).ok())
        .expect("codemode tool_result")
}

#[tokio::test]
async fn turn_media_read_answers_through_model_request() {
    let mut fx = fixture("media-read-answer");
    std::fs::write(fx.dir.join("pic.png"), png_bytes()).expect("seed png");
    let script = r#"return await tools.media_read({ path: "pic.png", query: "What color is this image?" });"#;
    let first = codemode_sse("call_mr", script);
    let (base, bodies, server) = start_mock(move |n| match n {
        1 => first.clone(),
        2 => http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("It is red."),
        ),
        _ => http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("done"),
        ),
    });
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "look",
            &params(10),
            &tool_ctx(&fx.dir),
            &vision_opts(base),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let seen = bodies.lock().expect("bodies");
    assert_eq!(seen.len(), 3, "outer + media request + outer: {seen:?}");
    let media_request = request_json(&seen[1]);
    assert_eq!(media_request["model"], "group/flash", "{media_request}");
    let messages = media_request["messages"].as_array().expect("messages");
    assert_eq!(messages.len(), 1, "{messages:?}");
    let parts = messages[0]["content"].as_array().expect("content parts");
    let url = parts[0]["image_url"]["url"].as_str().unwrap_or_default();
    assert!(
        url.starts_with("data:image/png;base64,iVBORw0KGgo"),
        "media request carries the image: {parts:?}"
    );
    assert_eq!(parts[1]["text"], "What color is this image?", "{parts:?}");
    drop(seen);
    let payload = tool_result(&fx.store, &fx.sid);
    assert_eq!(payload["name"], "codemode", "{payload}");
    assert_eq!(payload["is_error"], false, "{payload}");
    assert_eq!(payload["content"], "<log>It is red.</log>", "{payload}");
    assert!(payload.get("images").is_none(), "{payload}");
}

#[tokio::test]
async fn turn_media_read_text_only_model_errors() {
    let mut fx = fixture("media-read-textonly");
    std::fs::write(fx.dir.join("pic.png"), png_bytes()).expect("seed png");
    let script = r#"return await tools.media_read({ path: "pic.png" });"#;
    let first = codemode_sse("call_mr", script);
    let (base, bodies, server) = start_mock(move |n| match n {
        1 => first.clone(),
        _ => http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("done"),
        ),
    });
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "look",
            &params(10),
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let seen = bodies.lock().expect("bodies");
    assert_eq!(seen.len(), 2, "no media request for a text-only model");
    drop(seen);
    let payload = tool_result(&fx.store, &fx.sid);
    assert_eq!(payload["is_error"], false, "{payload}");
    assert!(
        payload["content"]
            .as_str()
            .unwrap_or_default()
            .contains("error: model group/flash does not accept image input"),
        "{}",
        payload["content"]
    );
}

#[tokio::test]
async fn turn_media_read_configured_image_model_and_default_query() {
    let mut fx = fixture("media-read-config");
    std::fs::write(fx.dir.join("pic.png"), png_bytes()).expect("seed png");
    let script = r#"return await tools.media_read({ path: "pic.png" });"#;
    let first = codemode_sse("call_mr", script);
    let (base, bodies, server) = start_mock(move |n| match n {
        1 => first.clone(),
        2 => http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("red rectangle"),
        ),
        _ => http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("done"),
        ),
    });
    let opts = opts_for(base.clone());
    let mut media_spec = opts.spec.clone().expect("session spec");
    media_spec.id = "vision/alt".to_owned();
    media_spec.caps.input = vec![InputModality::Text, InputModality::Image];
    let mut p = params(10);
    p.media_read.insert("image".to_owned(), media_spec);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "look",
            &p,
            &tool_ctx(&fx.dir),
            &opts,
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("no hang")
    .expect("turn ok");
    server.abort();
    assert_eq!(outcome.steps, 2, "{outcome:?}");
    let seen = bodies.lock().expect("bodies");
    assert_eq!(seen.len(), 3, "outer + media request + outer");
    let media_request = request_json(&seen[1]);
    assert_eq!(media_request["model"], "vision/alt", "{media_request}");
    let messages = media_request["messages"].as_array().expect("messages");
    assert_eq!(
        messages[0]["content"][1]["text"], "Describe this image.",
        "default query in the media request: {messages:?}"
    );
    drop(seen);
    let payload = tool_result(&fx.store, &fx.sid);
    assert_eq!(payload["content"], "<log>red rectangle</log>", "{payload}");
}
