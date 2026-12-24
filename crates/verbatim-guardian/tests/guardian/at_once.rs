//! Replays and starts tried many at once, each a few milliseconds of one
//! processor's work: thousands to a test, on processors that other tests'
//! Verbatims need.

use std::sync::atomic::{AtomicUsize, Ordering};

/// `with` of each of `all`, in no fixed order, on a third of the processors:
/// other tests' Verbatims need the rest. Threads of the lowest priority on every
/// processor would leave them all to those, but a build beside the tests would
/// leave such threads none (Claude, 2026-12-24).
pub fn each<T: Sync, U: Send>(all: &[T], with: impl Fn(&T) -> U + Sync) -> Vec<U> {
    let next = AtomicUsize::new(0);
    let one = || {
        let mut made = Vec::new();
        while let Some(each) = all.get(next.fetch_add(1, Ordering::Relaxed)) {
            made.push(with(each));
        }
        made
    };
    std::thread::scope(|scope| {
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let threads = threads.div_ceil(3);
        let each: Vec<_> = (0..threads).map(|_| scope.spawn(one)).collect();
        let each = each.into_iter();
        each.flat_map(|each| each.join().expect("one of them"))
            .collect()
    })
}
