//! Bound kernel execution without spin hints when kernel timing is bypassed.
#[derive(Clone, Copy, Default)]
pub(super) struct KernelProgress {
    unaccounted: u64,
}

impl KernelProgress {
    pub const fn new() -> Self {
        Self { unaccounted: 0 }
    }

    pub fn reset(&mut self) {
        self.unaccounted = 0;
    }

    pub fn record(&mut self, instructions: u32, interval: u32) -> u32 {
        assert!(interval > 0);
        self.unaccounted += u64::from(instructions);
        if self.unaccounted < u64::from(interval) {
            return 0;
        }
        let charges = self.unaccounted / u64::from(interval);
        self.unaccounted %= u64::from(interval);
        charges as u32
    }
}

#[cfg(test)]
mod tests {
    use super::KernelProgress;

    #[test]
    fn hintless_retry_loop_eventually_consumes_a_quantum() {
        let mut guard = KernelProgress::new();
        let mut charged_ps = 0u64;
        // Repeated 20-instruction retry loop, with no WFE/YIELD or user code.
        for _ in 0..1_000_000 {
            charged_ps += u64::from(guard.record(20, 65_536)) * 100 * 330;
        }
        assert!(charged_ps >= 10_000_000); // one 10 us quantum
    }

    #[test]
    fn short_kernel_paths_stay_free_and_user_or_hint_resets_the_guard() {
        let mut guard = KernelProgress::new();
        for _ in 0..100 {
            assert_eq!(guard.record(65_535, 65_536), 0);
            guard.reset();
        }
    }

    #[test]
    fn threshold_and_large_blocks_preserve_remainder() {
        let mut guard = KernelProgress::new();
        assert_eq!(guard.record(65_535, 65_536), 0);
        assert_eq!(guard.record(1, 65_536), 1);
        assert_eq!(guard.record(131_073, 65_536), 2);
        assert_eq!(guard.record(65_535, 65_536), 1);
    }
}
