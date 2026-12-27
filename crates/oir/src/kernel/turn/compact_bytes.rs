//! Serialized request-size estimation for the overflow cap (split from compact.rs for the 300-line gate).

use serde_json::Value;

use crate::kernel::llm::Request;
/// Approximate serialized size of a JSON value without allocating the
/// serialized string (OIR-73: request_bytes runs per step; escaping is
/// ignored, this only feeds the overflow-cap heuristic).
fn value_bytes(v: &Value) -> usize {
    match v {
        Value::Null => 4,
        Value::Bool(b) => usize::from(*b) + 4,
        Value::Number(n) => n.to_string().len(),
        Value::String(s) => s.len() + 2,
        Value::Array(a) => 2 + a.len() + a.iter().map(value_bytes).sum::<usize>(),
        Value::Object(o) => {
            2 + o.len()
                + o.iter()
                    .map(|(k, val)| k.len() + 3 + value_bytes(val))
                    .sum::<usize>()
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Counts `request_bytes` calls on the current thread (perf proof, C-1).
    static REQUEST_BYTES_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Test-only: `request_bytes` calls on this thread so far.
#[cfg(test)]
pub(super) fn request_bytes_calls() -> usize {
    REQUEST_BYTES_CALLS.with(std::cell::Cell::get)
}

pub(super) fn request_bytes(req: &Request) -> usize {
    #[cfg(test)]
    REQUEST_BYTES_CALLS.with(|c| c.set(c.get() + 1));
    let mut n =
        req.model.len() + req.system.as_ref().map_or(0, |s| s.len()) + value_bytes(&req.messages);
    for tool in req.tools.iter() {
        n += tool.name.len() + tool.description.len() + value_bytes(&tool.input_schema);
    }
    n
}
