//! Exponential backoff helper for BLE ANCS auto-reconnect (<= 5s SLA).

use std::time::Duration;

/// Default initial reconnect delay (250 ms).
pub const DEFAULT_INITIAL_BACKOFF_MS: u64 = 250;

/// Maximum reconnect delay ceiling (4000 ms, strictly <= 5s SLA).
pub const DEFAULT_MAX_BACKOFF_MS: u64 = 4_000;

/// Exponential backoff state machine for BLE reconnect loops.
#[derive(Debug, Clone)]
pub struct ReconnectBackoff {
    initial_ms: u64,
    max_ms: u64,
    current_ms: u64,
}

impl Default for ReconnectBackoff {
    fn default() -> Self {
        Self::new(DEFAULT_INITIAL_BACKOFF_MS, DEFAULT_MAX_BACKOFF_MS)
    }
}

impl ReconnectBackoff {
    /// Creates a new [`ReconnectBackoff`] with `max_ms` clamped to `<= 5000 ms`.
    #[must_use]
    pub fn new(initial_ms: u64, max_ms: u64) -> Self {
        let clamped_max = max_ms.clamp(1, 5_000);
        let clamped_init = initial_ms.clamp(1, clamped_max);
        Self {
            initial_ms: clamped_init,
            max_ms: clamped_max,
            current_ms: clamped_init,
        }
    }

    /// Returns the next backoff delay and doubles the internal interval up to `max_ms`.
    pub fn next_delay(&mut self) -> Duration {
        let delay = Duration::from_millis(self.current_ms);
        self.current_ms = self.current_ms.saturating_mul(2).min(self.max_ms);
        delay
    }

    /// Resets the backoff interval back to `initial_ms` upon stable connection.
    pub fn reset(&mut self) {
        self.current_ms = self.initial_ms;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_caps_within_5s_and_resets() {
        let mut backoff = ReconnectBackoff::default();
        assert_eq!(backoff.next_delay(), Duration::from_millis(250));
        assert_eq!(backoff.next_delay(), Duration::from_millis(500));
        assert_eq!(backoff.next_delay(), Duration::from_millis(1_000));
        assert_eq!(backoff.next_delay(), Duration::from_millis(2_000));
        assert_eq!(backoff.next_delay(), Duration::from_millis(4_000));
        assert_eq!(backoff.next_delay(), Duration::from_millis(4_000));
        assert!(backoff.next_delay() <= Duration::from_secs(5));

        backoff.reset();
        assert_eq!(backoff.next_delay(), Duration::from_millis(250));
    }
}
