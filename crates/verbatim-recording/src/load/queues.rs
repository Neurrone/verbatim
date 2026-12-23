//! What a log's lines have handed on between threads. Every channel of
//! Verbatim's keeps its sender's order and loses nothing it took, so a hand-off
//! taken behind an earlier one that no line takes means that a `take` is
//! missing. What is still waiting at the log's end was never taken: its receiver
//! ended first.
//!
//! Limit: speech's queue refuses a post where Windows is out of memory, which
//! leaves its `send` untaken (`Hands::refused`). Where a later one is taken, the
//! sound log is refused here too. So is one where what the audio thread did, refused
//! and kept to be posted again, was overtaken by a sound's end, which is posted
//! at once (Claude, 2026-12-24).

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;

use verbatim_windows_calls::api::route::Route;

use crate::ids::{LogId, ThreadNo};
use crate::line::{Kind, Sent};

/// One sender's end of one channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Queue {
    /// The thread's hand-offs on this route.
    Route(ThreadNo, Route),
    /// What the thread read of this child's pipe.
    Pipe(ThreadNo, LogId),
}

impl Queue {
    /// The queue that `thread`'s line of `kind` puts something on, if it does.
    const fn of(thread: ThreadNo, kind: &Kind) -> Option<Self> {
        if let Kind::Send(Sent::Hand { route, .. }) = kind {
            Some(Self::Route(thread, *route))
        } else if let Kind::Receive(receive) = kind {
            Some(Self::Pipe(thread, receive.at.pipe.child))
        } else {
            None
        }
    }
}

/// The hand-offs so far.
#[derive(Default)]
pub(super) struct Queues {
    /// Each, with its queue.
    handed: BTreeMap<NonZeroU64, Queue>,
    /// Those of each queue not taken, since the last lines lost.
    waiting: BTreeMap<Queue, BTreeSet<NonZeroU64>>,
    /// How many runs of lines were lost.
    lost: usize,
}

impl Queues {
    /// Takes line `n` of `thread`, of `kind`, which may put something on a queue.
    /// `lost` runs of lines were lost before it, which may have held a `take` of
    /// anything waiting at the last.
    pub(super) fn line(&mut self, (n, thread): (NonZeroU64, ThreadNo), kind: &Kind, lost: usize) {
        if lost != self.lost {
            self.lost = lost;
            self.waiting.clear();
        }
        if let Some(queue) = Queue::of(thread, kind) {
            self.handed.insert(n, queue);
            self.waiting.entry(queue).or_default().insert(n);
        }
    }

    /// Takes line `n`, and says whether a held line put it there.
    ///
    /// # Errors
    ///
    /// An earlier one of its queue still waits.
    pub(super) fn take(&mut self, n: NonZeroU64) -> Result<bool, String> {
        let Some(queue) = self.handed.get(&n) else {
            return Ok(false);
        };
        if let Some(waiting) = self.waiting.get_mut(queue)
            && waiting.remove(&n)
            && let Some(first) = waiting.first().filter(|first| **first < n)
        {
            return Err(format!(
                "a take of line {n}, though line {first}, handed on before it, was not taken"
            ));
        }
        Ok(true)
    }
}
