//! JSON string/number/schema emitters for the completions request body (C-4).
//!
//! serde_json escapes strings one byte at a time through a lookup table; the
//! context text is most of the request body, so this scanner skips clean
//! eight-byte chunks with SWAR tests and copies between escapes in runs.

use serde_json::Value;

pub(super) fn push_value(out: &mut Vec<u8>, value: &Value) {
    let _ = serde_json::to_writer(&mut *out, value);
}

/// Append one JSON string literal.
pub(super) fn push_str(out: &mut Vec<u8>, s: &str) {
    out.push(b'"');
    push_escaped(out, s);
    out.push(b'"');
}

/// Append the concatenation of the parts as one JSON string literal; escaping
/// is byte-local, so escaping the parts separately is the same as escaping
/// the joined string.
pub(super) fn push_joined(out: &mut Vec<u8>, parts: &[&str]) {
    out.push(b'"');
    for part in parts {
        push_escaped(out, part);
    }
    out.push(b'"');
}

pub(super) fn push_escaped(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let mut run = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 8 <= bytes.len() {
            let mut chunk = [0u8; 8];
            chunk.copy_from_slice(&bytes[i..i + 8]);
            if !chunk_dirty(chunk) {
                i += 8;
                continue;
            }
        }
        let b = bytes[i];
        if b == b'"' || b == b'\\' || b < 0x20 {
            out.extend_from_slice(&bytes[run..i]);
            push_escape(out, b);
            run = i + 1;
        }
        i += 1;
    }
    out.extend_from_slice(&bytes[run..]);
}

pub(super) fn push_escape(out: &mut Vec<u8>, b: u8) {
    match b {
        b'"' => out.extend_from_slice(b"\\\""),
        b'\\' => out.extend_from_slice(b"\\\\"),
        0x08 => out.extend_from_slice(b"\\b"),
        0x09 => out.extend_from_slice(b"\\t"),
        0x0a => out.extend_from_slice(b"\\n"),
        0x0c => out.extend_from_slice(b"\\f"),
        0x0d => out.extend_from_slice(b"\\r"),
        other => {
            const HEX: &[u8; 16] = b"0123456789abcdef";
            out.extend_from_slice(b"\\u00");
            out.push(HEX[usize::from(other >> 4)]);
            out.push(HEX[usize::from(other & 0x0f)]);
        }
    }
}

const QUOTES: u64 = 0x2222_2222_2222_2222;
const SLASHES: u64 = 0x5c5c_5c5c_5c5c_5c5c;
const ONES: u64 = 0x0101_0101_0101_0101;
const HIGHS: u64 = 0x8080_8080_8080_8080;
const SPACES: u64 = 0x2020_2020_2020_2020;

/// True when an 8-byte chunk holds a byte that needs escaping: a quote, a
/// backslash or a control byte below 0x20. May over-report, never misses.
#[inline]
pub(super) fn chunk_dirty(chunk: [u8; 8]) -> bool {
    let x = u64::from_le_bytes(chunk);
    let quotes = x ^ QUOTES;
    let slashes = x ^ SLASHES;
    let has_quote = quotes.wrapping_sub(ONES) & !quotes & HIGHS;
    let has_slash = slashes.wrapping_sub(ONES) & !slashes & HIGHS;
    let has_ctrl = x.wrapping_sub(SPACES) & !x & HIGHS;
    (has_quote | has_slash | has_ctrl) != 0
}
