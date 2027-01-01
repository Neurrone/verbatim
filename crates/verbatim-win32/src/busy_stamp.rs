//! The busy stamp by which other threads and processes see whether a thread is in a
//! turn, and since when: one integer in memory they share, the performance counter
//! as the turn began, 0 while the thread waits. Core's thread writes one
//! (ADR 0010, "The guardian"). No call here waits or takes a lock.

use std::sync::atomic::{AtomicU64, Ordering};

use verbatim_model::CoreThread;

/// The one writer of a stamp: neither `Clone` nor `Copy`, moved to the thread whose
/// turns it marks.
#[derive(Debug)]
pub struct StampWriter(&'static AtomicU64);

impl StampWriter {
    /// The writer of the stamp that `stamp` holds, such as one on a page shared with
    /// another process; its caller makes one of each.
    #[must_use]
    pub const fn over(stamp: &'static AtomicU64) -> Self {
        Self(stamp)
    }

    /// A stamp no other process reads, and a reader of it, for a Core
    /// that runs with no guardian, as in its tests.
    #[must_use]
    pub fn private() -> (Self, StampReader) {
        let stamp: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(0)));
        (Self(stamp), StampReader(stamp))
    }

    /// Marks its thread busy from now: the performance counter, never 0.
    pub fn busy(&self) {
        let now = u64::try_from(crate::clock::counter()).unwrap_or(1).max(1);
        // Relaxed: no other data is published through it.
        self.0.store(now, Ordering::Relaxed);
    }

    /// Marks its thread idle, just before it waits, giving the turn
    /// it ends as the stamp held it.
    #[must_use = "the turn it ends is its thread's overrun report's"]
    pub fn idle(&self) -> CoreThread {
        // Relaxed, as the store; this thread is the stamp's one writer.
        CoreThread::of_stamp(self.0.swap(0, Ordering::Relaxed))
    }

    /// A reader of this stamp, for another thread of its process.
    #[must_use]
    pub const fn reader(&self) -> StampReader {
        StampReader(self.0)
    }
}

/// A reader of a busy stamp, which can only load it.
#[derive(Clone, Copy, Debug)]
pub struct StampReader(&'static AtomicU64);

impl StampReader {
    /// Its thread as the stamp shows it now: one relaxed load.
    #[must_use]
    pub fn read(&self) -> CoreThread {
        CoreThread::of_stamp(self.0.load(Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another thread sees a turn begin and end by the stamp its thread
    /// writes, which gives back the turn it ends.
    #[test]
    fn a_turn_is_read_by_its_stamp() {
        let (stamp, reader) = StampWriter::private();
        assert_eq!(reader.read(), CoreThread::Waiting);
        stamp.busy();
        let busy = reader.read();
        assert!(matches!(busy, CoreThread::Busy { .. }), "{busy:?}");
        assert_eq!(stamp.idle(), busy);
        assert_eq!(reader.read(), CoreThread::Waiting);
    }
}
