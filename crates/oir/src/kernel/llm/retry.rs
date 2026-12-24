use std::time::Duration;

pub const MAX_ATTEMPTS: u32 = 8;

#[derive(Debug, Clone)]
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
    pub max_retry_after: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: MAX_ATTEMPTS,
            base_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(60),
            max_retry_after: Duration::from_secs(300),
        }
    }
}

/// Delay in ms after the given 1-based failed attempt, default policy.
/// Exponential from 1s capped at 60s; Retry-After capped at 300s.
pub fn retry_delay_ms(failed_attempt: u32, retry_after_ms: Option<u64>) -> u64 {
    if failed_attempt == 0 {
        return 0;
    }
    let ms = RetryPolicy::default().delay_after(failed_attempt, retry_after_ms);
    u64::try_from(ms.as_millis()).unwrap_or(u64::MAX)
}
