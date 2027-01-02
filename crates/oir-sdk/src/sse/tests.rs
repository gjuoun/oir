use super::*;
use serde_json::json;

fn frame(id: Option<&str>, event: &str, data: &str) -> SseFrame {
    SseFrame {
        id: id.map(str::to_owned),
        event: event.to_owned(),
        data: data.to_owned(),
    }
}

#[test]
fn split_chunks_and_heartbeat_comments_dropped() {
    let mut parser = SseParser::new();
    let mut frames = Vec::new();
    frames.extend(parser.push("id: 41\nev"));
    frames.extend(parser.push("ent: TEXT_MESSAGE_CONTENT\ndata: {\"contentDelta\":\"he"));
    frames.extend(parser.push("llo\"}\n\n: heartbeat\n\n"));
    frames.extend(parser.push("id: 42\nevent: CUSTOM\ndata: {\"a\":1}\ndata: {\"b\":2}\n\n"));
    assert_eq!(
        frames,
        vec![
            frame(
                Some("41"),
                "TEXT_MESSAGE_CONTENT",
                "{\"contentDelta\":\"hello\"}"
            ),
            frame(Some("42"), "CUSTOM", "{\"a\":1}\n{\"b\":2}"),
        ]
    );
}

#[test]
fn crlf_whole_body_and_unterminated_tail_flush() {
    let frames = parse_sse_frames("id: 7\r\nevent: X\r\ndata: hi\r\n\r\nid: 8\ndata: tail");
    assert_eq!(
        frames,
        vec![
            frame(Some("7"), "X", "hi"),
            frame(Some("8"), "message", "tail"),
        ]
    );
}

#[test]
fn crlf_split_across_chunks_does_not_split_frame() {
    let mut parser = SseParser::new();
    assert_eq!(
        parser.push("id: 9\r\ndata: line1\r"),
        Vec::<SseFrame>::new()
    );
    let frames = parser.push("\ndata: line2\r\n\r\n");
    assert_eq!(frames, vec![frame(Some("9"), "message", "line1\nline2")]);
    let mut p2 = SseParser::new();
    assert_eq!(p2.push("data: a\r"), Vec::<SseFrame>::new());
    assert_eq!(p2.push("data: b\r\r"), Vec::<SseFrame>::new());
    assert_eq!(p2.flush(), vec![frame(None, "message", "a\nb")]);
}

#[test]
fn unterminated_tail_is_not_emitted_by_push() {
    let mut parser = SseParser::new();
    assert_eq!(parser.push("id: 5\ndata: partial"), Vec::<SseFrame>::new());
    assert!(parser.buffered_len() > 0);
    let mut parser = SseParser::new();
    assert_eq!(parser.push(": heartbeat\n\n"), Vec::<SseFrame>::new());
    assert_eq!(parser.push("event: ping\n\n"), Vec::<SseFrame>::new());
    let frames = parser.push("id: 6\ndata: done\n\n");
    assert_eq!(frames, vec![frame(Some("6"), "message", "done")]);
}

#[test]
fn field_parsing_edges() {
    let mut parser = SseParser::new();
    let frames = parser.push(
        "data\n\nid: a\0b\ndata:  spaced\n\nevent: only\n\nid: 1\nevent: E\ndata: x\ndata: y\n\n",
    );
    assert_eq!(
        frames,
        vec![
            frame(None, "message", ""),
            frame(None, "message", " spaced"),
            frame(Some("1"), "E", "x\ny"),
        ]
    );
}

#[test]
fn stream_event_parses_json_and_lifts_cursors() {
    let f = frame(
        Some("41"),
        "TEXT_MESSAGE_CONTENT",
        "{\"session_id\":\"s1\",\"seq\":2,\"contentDelta\":\"hi\"}",
    );
    let ev = stream_event(&f);
    assert_eq!(ev.id.as_deref(), Some("41"));
    assert_eq!(ev.global_id, Some(41));
    assert_eq!(ev.session_id.as_deref(), Some("s1"));
    assert_eq!(ev.seq, Some(2));
    assert_eq!(
        ev.data,
        json!({"session_id": "s1", "seq": 2, "contentDelta": "hi"})
    );
    assert_eq!(ev.raw, f.data);
}

#[test]
fn stream_event_keeps_raw_non_json_data() {
    let f = frame(Some("not-a-number"), "message", "plain");
    let ev = stream_event(&f);
    assert_eq!(ev.data, json!("plain"));
    assert_eq!(ev.global_id, None);
    assert_eq!(ev.session_id, None);
    assert_eq!(ev.seq, None);
    let f2 = frame(Some(" 42 "), "message", "[1]");
    assert_eq!(stream_event(&f2).global_id, Some(42));
    let f3 = frame(Some("1e3"), "message", "{}");
    assert_eq!(stream_event(&f3).global_id, Some(1000));
}

#[test]
fn global_id_and_seq_documented_narrowing_matches_ts_fallback() {
    // Panel Number() accepts hex, fractional and out-of-i64 ids; this
    // core narrows to integers fitting i64 (same as packages/sdk TS).
    assert_eq!(
        stream_event(&frame(Some("0x10"), "X", "{}")).global_id,
        None
    );
    assert_eq!(stream_event(&frame(Some("1.5"), "X", "{}")).global_id, None);
    assert_eq!(
        stream_event(&frame(Some("9223372036854775808"), "X", "{}")).global_id,
        None
    );
    assert_eq!(stream_event(&frame(Some(""), "X", "{}")).global_id, Some(0));
    assert_eq!(
        stream_event(&frame(Some("+41"), "X", "{}")).global_id,
        Some(41)
    );
    let ev = stream_event(&frame(
        Some("1"),
        "X",
        "{\"session_id\":\"s1\",\"seq\":1.5}",
    ));
    assert_eq!(ev.session_id.as_deref(), Some("s1"));
    assert_eq!(ev.seq, None);
}
