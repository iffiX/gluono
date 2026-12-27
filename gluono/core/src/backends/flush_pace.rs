//! The pace of a write's flushes to the disk: a flush after each fixed
//! number of bytes, so the flush at the write's end covers the bytes since
//! the last one alone.

/// Counts a write's bytes and tells when a flush is due.
#[derive(Debug, Clone, Copy)]
pub(super) struct FlushPace {
    step: u64,
    unflushed: u64,
}

impl FlushPace {
    /// Returns the pace of a flush after each `step` bytes.
    pub(super) fn new(step: u64) -> Self {
        Self { step, unflushed: 0 }
    }

    /// Counts bytes written, and returns whether a flush is due: each time
    /// the bytes since the last flush reach the step. The count starts
    /// again from zero at a flush.
    pub(super) fn wrote(&mut self, bytes: u64) -> bool {
        self.unflushed = self.unflushed.saturating_add(bytes);
        if self.unflushed < self.step {
            return false;
        }
        self.unflushed = 0;
        true
    }
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    #[test]
    fn a_flush_is_due_each_time_the_step_is_reached() {
        let mut pace = FlushPace::new(100);
        let due: Vec<bool> = [40, 40, 40, 100, 1, 99, 250]
            .into_iter()
            .map(|bytes| pace.wrote(bytes))
            .collect();
        assert_eq!(due, [false, false, true, true, false, true, true]);
    }

    #[test]
    fn a_write_shorter_than_the_step_has_no_flush_before_its_end() {
        let mut pace = FlushPace::new(64 * 1024 * 1024);
        assert!((0..1000).all(|_| !pace.wrote(65_536)));
    }

    #[test]
    fn the_flushes_of_a_whole_object_follow_its_size() {
        let mut pace = FlushPace::new(16);
        let flushes = (0..1024).filter(|_| pace.wrote(1)).count();
        assert_eq!(flushes, 64);
    }
}
