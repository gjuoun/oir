use super::{CostBreakdown, compute};
use crate::kernel::catalog::Cost;
use crate::kernel::llm::Usage;
#[test]
fn cost_compute_breakdown() {
    let usage = Usage {
        input_tokens: 500_000,
        output_tokens: 1_000_000,
        cache_read_tokens: 500_000,
        cache_write_tokens: 100_000,
    };
    let cost = Cost {
        input: 2.0,
        output: 6.0,
        cache_read: 0.25,
        cache_write: 1.0,
    };
    let b = compute(&usage, &cost);
    assert!((b.input - 1.0).abs() < 1e-9, "{b:?}");
    assert!((b.output - 6.0).abs() < 1e-9, "{b:?}");
    assert!((b.cache_read - 0.125).abs() < 1e-9, "{b:?}");
    assert!((b.cache_write - 0.1).abs() < 1e-9, "{b:?}");
    assert!((b.total - 7.225).abs() < 1e-9, "{b:?}");
    let zero = compute(&usage, &Cost::default());
    assert_eq!(zero, CostBreakdown::default());
    assert_eq!(zero.total, 0.0);
}
