//! A checkpoint's parts held to the log around them
//! (`books/dev/src/explanation/design/dumps.md`, "Checkpoints"): a root part's
//! thread table against the `thread` lines the log holds, and each part's
//! `minted` against the ids and reference numbers its thread gave before and
//! after its line.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;

use super::given::Given;
use crate::ids::ThreadNo;
use crate::line::{Checkpoint, Part, ThreadStart};

/// What the checks of a log's parts have seen so far.
#[derive(Default)]
pub(super) struct Parts {
    /// Each `thread` line the log holds, by its thread.
    threads: BTreeMap<ThreadNo, ThreadStart>,
    /// Each part's line, its thread, its `minted`, and how many ids of its
    /// thread the log had given before it.
    written: Vec<(NonZeroU64, ThreadNo, u32, usize)>,
    /// Each root part's line.
    roots: BTreeSet<NonZeroU64>,
}

/// How many of the numbers `thread` gave at or below `minted` are in `given`.
fn at_or_below(given: &Given, thread: ThreadNo, minted: u32) -> usize {
    given.by(thread).filter(|(_, n)| n.get() <= minted).count()
}

impl Parts {
    /// Whether line `n` is a root part.
    pub(super) fn roots(&self, n: NonZeroU64) -> bool {
        self.roots.contains(&n)
    }

    /// Whether the log held a root part so far.
    pub(super) fn any_root(&self) -> bool {
        !self.roots.is_empty()
    }

    /// Takes `thread`'s `thread` line.
    pub(super) fn thread(&mut self, thread: ThreadNo, start: &ThreadStart) {
        self.threads.insert(thread, start.clone());
    }

    /// Takes the part `checkpoint`, line `n` of `thread`, written when the
    /// log had given `given` and numbered threads up to `highest`.
    ///
    /// # Errors
    ///
    /// Its thread table differs from a `thread` line the log holds or
    /// numbers fewer threads than the log, or an id its thread gave before
    /// it is past its `minted`.
    pub(super) fn part(
        &mut self,
        (n, thread): (NonZeroU64, ThreadNo),
        checkpoint: &Checkpoint,
        given: &Given,
        highest: Option<ThreadNo>,
    ) -> Result<(), String> {
        if let Part::Root { threads, .. } = &checkpoint.part {
            self.table(threads, highest)?;
            self.roots.insert(n);
        }
        let minted = checkpoint.minted;
        if let Some((past, _)) = given.by(thread).find(|(_, n)| n.get() > minted) {
            return Err(format!(
                "{past} was given before the part, which says its thread minted {minted}"
            ));
        }
        let before = at_or_below(given, thread, minted);
        self.written.push((n, thread, minted, before));
        Ok(())
    }

    /// Holds a root part's thread table, `threads`, to the `thread` lines
    /// the log holds, which number threads up to `highest`.
    fn table(&self, threads: &[ThreadStart], highest: Option<ThreadNo>) -> Result<(), String> {
        for (number, start) in &self.threads {
            let at = usize::try_from(number.0.get())
                .ok()
                .and_then(|n| n.checked_sub(1));
            if at.and_then(|at| threads.get(at)) != Some(start) {
                return Err(format!(
                    "the part's thread table differs from thread {}'s line",
                    number.0
                ));
            }
        }
        let numbered = highest.map_or(0, |top| usize::try_from(top.0.get()).unwrap_or(usize::MAX));
        if threads.len() < numbered {
            return Err(format!(
                "the part's thread table holds {} threads, though the log numbered {numbered}",
                threads.len()
            ));
        }
        Ok(())
    }

    /// Holds each part to the ids its thread gave after it, `given` being
    /// every reference the log gave.
    ///
    /// # Errors
    ///
    /// The part's line and why: an id its thread gave after it is at or
    /// below its `minted`.
    pub(super) fn finish(&self, given: &Given) -> Result<(), (NonZeroU64, String)> {
        for &(n, thread, minted, before) in &self.written {
            if at_or_below(given, thread, minted) != before {
                return Err((
                    n,
                    format!("an id given after the part is at or below its minted {minted}"),
                ));
            }
        }
        Ok(())
    }
}
