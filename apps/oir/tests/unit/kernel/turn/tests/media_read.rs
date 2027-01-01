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
fn vision_opts(base: &str) -> StreamOptions {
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
    let (base, bodies, server) = seq_mock(vec![
        codemode_sse("call_mr", script),
        tr("It is red."),
        tr("done"),
    ]);
    let cancel = CancellationToken::new();
    let res = run_turn_collect(&mut fx, "look", vision_opts(&base), &params(), &cancel)
        .await
        .0;
    ok(&server, res, 2);
    let seen = bodies_len(&bodies, 3, "outer + media request + outer").expect("bodies");
    let media_request = request_json(&seen[1]);
    assert_eq!(media_request["model"], "group/flash");
    let messages = media_request["messages"].as_array().expect("messages");
    assert_eq!(messages.len(), 1);
    let parts = messages[0]["content"].as_array().expect("content parts");
    let url = parts[0]["image_url"]["url"].as_str().unwrap_or_default();
    assert!(url.starts_with("data:image/png;base64,iVBORw0KGgo"));
    assert_eq!(parts[1]["text"], "What color is this image?");
    drop(seen);
    let payload = tool_result(&fx.store, &fx.sid);
    assert_eq!(payload["name"], "codemode");
    assert_eq!(payload["is_error"], false);
    assert_eq!(payload["content"], "<log>It is red.</log>");
    assert!(payload.get("images").is_none());
}
#[tokio::test]
async fn turn_media_read_text_only_model_errors() {
    let mut fx = fixture("media-read-textonly");
    std::fs::write(fx.dir.join("pic.png"), png_bytes()).expect("seed png");
    let script = r#"return await tools.media_read({ path: "pic.png" });"#;
    let (base, bodies, server) = seq_mock(vec![codemode_sse("call_mr", script), tr("done")]);
    let cancel = CancellationToken::new();
    let res = run_turn_collect(&mut fx, "look", opts_for(&base), &params(), &cancel)
        .await
        .0;
    ok(&server, res, 2);
    let seen = bodies_len(&bodies, 2, "no media request for a text-only model").expect("bodies");
    drop(seen);
    let payload = tool_result(&fx.store, &fx.sid);
    assert_eq!(payload["is_error"], false);
    let __a0 = "error: model group/flash does not accept image input";
    has(payload["content"].as_str().unwrap_or_default(), __a0);
}
#[tokio::test]
async fn turn_media_read_configured_image_model_and_default_query() {
    let mut fx = fixture("media-read-config");
    std::fs::write(fx.dir.join("pic.png"), png_bytes()).expect("seed png");
    let script = r#"return await tools.media_read({ path: "pic.png" });"#;
    let (base, bodies, server) = seq_mock(vec![
        codemode_sse("call_mr", script),
        tr("red rectangle"),
        tr("done"),
    ]);
    let opts = opts_for(&base);
    let mut media_spec = opts.spec.clone().expect("session spec");
    media_spec.id = "vision/alt".to_owned();
    media_spec.caps.input = vec![InputModality::Text, InputModality::Image];
    let mut p = params();
    p.media_read.insert("image".to_owned(), media_spec);
    let cancel = CancellationToken::new();
    let res = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            TurnRun::new(
                &fx.sid,
                Some("look"),
                &p,
                &tool_ctx(&fx.dir),
                &opts,
                &cancel,
            ),
            &mut |_t: &str| {},
            &mut |_e: TurnEvent| {},
        ),
    )
    .await;
    ok(&server, res, 2);
    let seen = bodies_len(&bodies, 3, "outer + media request + outer").expect("bodies");
    let media_request = request_json(&seen[1]);
    assert_eq!(media_request["model"], "vision/alt");
    let messages = media_request["messages"].as_array().expect("messages");
    assert_eq!(messages[0]["content"][1]["text"], "Describe this image.");
    drop(seen);
    let payload = tool_result(&fx.store, &fx.sid);
    assert_eq!(payload["content"], "<log>red rectangle</log>");
}
