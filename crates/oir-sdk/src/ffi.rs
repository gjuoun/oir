//! C-ABI exports for `wasm32-unknown-unknown`, loaded with
//! `WebAssembly.instantiate` in bun/node/browser (no WASI host, no bindgen
//! glue; the TS fallback covers load failure).
//!
//! Exports:
//! - `oir_alloc(len) -> ptr` / `oir_free(ptr, len)` — caller-owned buffers.
//! - `oir_parse_sse(input, len, out_len) -> ptr` — whole-body SSE parse
//!   (`push` + `flush`), returns a JSON array of `SseFrame`.
//! - `oir_parse_event(input, len, out_len) -> ptr` — one `SseFrame` JSON to
//!   `StreamEvent` JSON.
//! - `oir_parse_json(input, len, out_len) -> ptr` — payload codec: input parsed
//!   as JSON when valid, else a JSON string (value-or-raw-string).
//!
//! Every parse call returns a freshly allocated buffer whose byte length is
//! written to `out_len`; free it with `oir_free(ptr, len)`. Invalid UTF-8
//! input yields the JSON object `{"error":"invalid utf-8"}`; a null
//! `out_len` returns null.

#![allow(unsafe_code)]

use std::ptr;

use serde_json::{Value, json};

use crate::codec::payload_value;
use crate::sse::{parse_sse_frames, stream_event};
use crate::types::SseFrame;

/// Allocates a zeroed caller-owned buffer of `len` bytes (len 0 still returns
/// a non-null dangling pointer). Free with [`oir_free`].
#[unsafe(no_mangle)]
pub extern "C" fn oir_alloc(len: usize) -> *mut u8 {
    let boxed = vec![0_u8; len].into_boxed_slice();
    Box::into_raw(boxed).cast::<u8>()
}

/// # Safety
/// `ptr` must be null or a pointer returned by [`oir_alloc`] or one of the
/// `oir_parse_*` exports, with `len` equal to the length passed to or
/// written by that call. The pointer must not be used after this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn oir_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: per the contract above, ptr/len come from a leaked boxed
    // slice (Box<[u8]>), so rebuilding the fat pointer and dropping the
    // box frees the exact original allocation.
    unsafe {
        let slice = ptr::slice_from_raw_parts_mut(ptr, len);
        drop(Box::from_raw(slice));
    }
}

/// # Safety
/// `input` must point to `input_len` readable bytes; `out_len` must be null
/// or point to a writable `usize`. Returns null when `out_len` is null;
/// otherwise a buffer to free with [`oir_free`] using the written length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn oir_parse_sse(
    input: *const u8,
    input_len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    if out_len.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: caller guarantees input points to input_len readable bytes.
    let text = unsafe { read_input(input, input_len) };
    let result = match text {
        Some(text) => {
            let frames = parse_sse_frames(text);
            serde_json::to_value(&frames).unwrap_or_else(|_| json!({"error": "encode failed"}))
        }
        None => json!({"error": "invalid utf-8"}),
    };
    // SAFETY: out_len was checked non-null above.
    unsafe { write_output(&result, out_len) }
}

/// # Safety
/// `input` must point to `input_len` readable bytes; `out_len` must be null
/// or point to a writable `usize`. Returns null when `out_len` is null;
/// otherwise a buffer to free with [`oir_free`] using the written length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn oir_parse_event(
    input: *const u8,
    input_len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    if out_len.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: caller guarantees input points to input_len readable bytes.
    let text = unsafe { read_input(input, input_len) };
    let result = match text {
        Some(text) => match serde_json::from_str::<SseFrame>(text) {
            Ok(frame) => {
                let event = stream_event(&frame);
                serde_json::to_value(&event).unwrap_or_else(|_| json!({"error": "encode failed"}))
            }
            Err(e) => json!({"error": format!("invalid frame json: {e}")}),
        },
        None => json!({"error": "invalid utf-8"}),
    };
    // SAFETY: out_len was checked non-null above.
    unsafe { write_output(&result, out_len) }
}

/// # Safety
/// `input` must point to `input_len` readable bytes; `out_len` must be null
/// or point to a writable `usize`. Returns null when `out_len` is null;
/// otherwise a buffer to free with [`oir_free`] using the written length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn oir_parse_json(
    input: *const u8,
    input_len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    if out_len.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: caller guarantees input points to input_len readable bytes.
    let text = unsafe { read_input(input, input_len) };
    let result = match text {
        Some(text) => payload_value(text),
        None => json!({"error": "invalid utf-8"}),
    };
    // SAFETY: out_len was checked non-null above.
    unsafe { write_output(&result, out_len) }
}

unsafe fn read_input<'a>(input: *const u8, input_len: usize) -> Option<&'a str> {
    if input.is_null() {
        return if input_len == 0 { Some("") } else { None };
    }
    // SAFETY: caller guarantees input points to input_len readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(input, input_len) };
    std::str::from_utf8(bytes).ok()
}

unsafe fn write_output(value: &Value, out_len: *mut usize) -> *mut u8 {
    let boxed = value.to_string().into_bytes().into_boxed_slice();
    let len = boxed.len();
    let raw = Box::into_raw(boxed).cast::<u8>();
    // SAFETY: caller guarantees out_len points to a writable usize slot.
    unsafe {
        *out_len = len;
    }
    raw
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn take(ptr: *mut u8, len: usize) -> String {
        assert!(!ptr.is_null(), "null result pointer");
        // SAFETY: ptr/len come from an oir_parse_* export and are freed here.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
        // SAFETY: matching oir_free contract for the same allocation.
        unsafe { oir_free(ptr, len) };
        String::from_utf8(bytes).unwrap_or_default()
    }

    fn call_parse(
        f: unsafe extern "C" fn(*const u8, usize, *mut usize) -> *mut u8,
        input: &str,
    ) -> Result<Value, String> {
        let mut out_len = 0_usize;
        // SAFETY: input bytes are valid for the call; out_len is a live slot.
        let ptr = unsafe { f(input.as_ptr(), input.len(), &raw mut out_len) };
        let text = take(ptr, out_len);
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }

    #[test]
    fn alloc_free_round_trip() {
        let ptr = oir_alloc(8);
        assert!(!ptr.is_null());
        // SAFETY: oir_alloc(8) returned 8 writable bytes.
        unsafe {
            std::slice::from_raw_parts_mut(ptr, 8).copy_from_slice(b"wasm-sdk");
        }
        // SAFETY: same allocation and length returned by oir_alloc(8).
        unsafe { oir_free(ptr, 8) };
        // SAFETY: null is explicitly a no-op in the oir_free contract.
        unsafe { oir_free(ptr::null_mut(), 0) };
    }

    #[test]
    fn parse_sse_export_returns_frames_json() -> Result<(), String> {
        let input = "id: 41\nevent: TEXT_MESSAGE_CONTENT\ndata: {\"contentDelta\":\"he\"}\n\n: heartbeat\n\n";
        let value = call_parse(oir_parse_sse, input)?;
        assert_eq!(
            value,
            json!([{
                "id": "41",
                "event": "TEXT_MESSAGE_CONTENT",
                "data": "{\"contentDelta\":\"he\"}"
            }])
        );
        Ok(())
    }

    #[test]
    fn parse_event_export_returns_stream_event_json() -> Result<(), String> {
        let input = r#"{"id":"41","event":"TEXT_MESSAGE_CONTENT","data":"{\"session_id\":\"s1\",\"seq\":2}"}"#;
        let value = call_parse(oir_parse_event, input)?;
        assert_eq!(value["id"], json!("41"));
        assert_eq!(value["globalId"], json!(41));
        assert_eq!(value["sessionId"], json!("s1"));
        assert_eq!(value["seq"], json!(2));
        assert_eq!(value["raw"], json!("{\"session_id\":\"s1\",\"seq\":2}"));
        let bad = call_parse(oir_parse_event, "not json")?;
        assert!(bad.get("error").is_some());
        Ok(())
    }

    #[test]
    fn parse_json_export_is_value_or_raw_string() -> Result<(), String> {
        assert_eq!(call_parse(oir_parse_json, "{\"a\":1}")?, json!({"a": 1}));
        assert_eq!(call_parse(oir_parse_json, "plain")?, json!("plain"));
        assert_eq!(call_parse(oir_parse_json, "")?, json!(""));
        Ok(())
    }

    #[test]
    fn invalid_utf8_and_null_out_len() {
        let mut out_len = 0_usize;
        let bad = [0xff_u8, 0xfe];
        // SAFETY: bad bytes are readable for their length; out_len is live.
        let ptr = unsafe { oir_parse_sse(bad.as_ptr(), bad.len(), &raw mut out_len) };
        let text = take(ptr, out_len);
        assert_eq!(text, "{\"error\":\"invalid utf-8\"}");
        // SAFETY: a null out_len pointer is allowed by the export contract.
        let null_out = unsafe { oir_parse_sse(b"".as_ptr(), 0, ptr::null_mut()) };
        assert!(null_out.is_null());
    }
}
