//! Cost computation (OIR-67): usage x per-million-token prices (USD).

use crate::kernel::catalog::Cost;
use crate::kernel::llm::Usage;

/// Cost breakdown in USD.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CostBreakdown {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub total: f64,
}

/// Compute USD cost from usage and per-million-token prices. Unconfigured
/// prices (all zero) yield an all-zero breakdown.
#[allow(clippy::cast_precision_loss)]
pub fn compute(usage: &Usage, cost: &Cost) -> CostBreakdown {
    let per_million = |tokens: u64, price: f64| -> f64 { (tokens as f64) * price / 1_000_000.0 };
    let input = per_million(usage.input_tokens, cost.input);
    let output = per_million(usage.output_tokens, cost.output);
    let cache_read = per_million(usage.cache_read_tokens, cost.cache_read);
    let cache_write = per_million(usage.cache_write_tokens, cost.cache_write);
    CostBreakdown {
        input,
        output,
        cache_read,
        cache_write,
        total: input + output + cache_read + cache_write,
    }
}

#[cfg(test)]
mod tests {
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
}
