//! The ring's words: the one module of hand-written concurrency, a seqlock
//! over the frames and single-writer words over the panic slots, the named
//! exception to CLAUDE.md's "no hand-written concurrency" (Dickson,
//! 2026-12-20). Every load and store of a ring's words is here; the rest of
//! [`crate::ring`] works on plain values.
//!
//! The writer, under the ring's lock, writes a frame in three ordered
//! steps: `reserved` as the frame's end (relaxed), then a release fence;
//! the frame's words (relaxed); `written` as the frame's end (release). A
//! panic slot's sequence word is odd while it is written: the odd value
//! (relaxed), a release fence, the slot's words (relaxed), the next even
//! value (release).
//!
//! The copy reads `start_end` and then `written` (acquire), each panic
//! slot's sequence word (acquire), every word (relaxed), then issues an
//! acquire fence and reads `reserved` and the slots' sequence words again.
//! A data load that saw a newer frame's store also sees that frame's
//! `reserved`, so the loader, which keeps only frames above
//! `max(written, reserved)` less the capacity, never keeps a torn one; a
//! slot whose sequence word moved during the copy is torn.

use std::sync::atomic::{AtomicU64, Ordering, fence};

use super::layout::{Layout, RESERVED, START_END, WRITTEN};

/// A ring's words, as its writer stores them.
pub(super) struct Words<W> {
    words: W,
}

impl<W: AsRef<[AtomicU64]>> Words<W> {
    /// `words`, which hold zeros.
    pub(super) const fn new(words: W) -> Self {
        Self { words }
    }

    /// The words, for a copy.
    pub(super) fn all(&self) -> &[AtomicU64] {
        self.words.as_ref()
    }

    /// How many there are.
    pub(super) fn len(&self) -> usize {
        self.all().len()
    }

    /// The word at `index` as the writer itself stored it; none past the
    /// end.
    pub(super) fn own(&self, index: usize) -> Option<u64> {
        self.all()
            .get(index)
            .map(|word| word.load(Ordering::Relaxed))
    }

    /// Stores `values` at their indexes, relaxed: the magic word and the
    /// start region, which no copy reads before [`Self::publish_start`].
    /// An index past the end is not stored; the writer's layout computes
    /// none.
    pub(super) fn put(&self, values: impl Iterator<Item = (usize, u64)>) {
        for (index, value) in values {
            if let Some(word) = self.all().get(index) {
                word.store(value, Ordering::Relaxed);
                stored();
            }
        }
    }

    /// Stores `start_end`, releasing the start region to a copy.
    pub(super) fn publish_start(&self, value: u64) {
        if let Some(word) = self.all().get(START_END) {
            word.store(value, Ordering::Release);
            stored();
        }
    }

    /// Writes one frame ending at absolute offset `end`, its words at
    /// their indexes, in the three ordered steps.
    pub(super) fn frame(&self, end: u64, values: impl Iterator<Item = (usize, u64)>) {
        if let Some(reserved) = self.all().get(RESERVED) {
            reserved.store(end, Ordering::Relaxed);
            stored();
        }
        fence(Ordering::Release);
        self.put(values);
        if let Some(written) = self.all().get(WRITTEN) {
            written.store(end, Ordering::Release);
            stored();
        }
    }

    /// Writes one panic slot, whose sequence word is at `seq`, ending it at
    /// the even `next`, with `values` at their indexes.
    pub(super) fn slot(&self, seq: usize, next: u64, values: impl Iterator<Item = (usize, u64)>) {
        let Some(word) = self.all().get(seq) else {
            return;
        };
        word.store(next.wrapping_sub(1), Ordering::Relaxed);
        stored();
        fence(Ordering::Release);
        self.put(values);
        word.store(next, Ordering::Release);
        stored();
    }
}

#[cfg(test)]
thread_local! {
    /// What a test runs after each store the writer makes, on the
    /// writer's thread: a whole copy, for the tear test. No product code
    /// sets it.
    pub(super) static BETWEEN_STORES: std::cell::RefCell<Option<Box<dyn FnMut()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs the test's copy after a store.
#[cfg(test)]
fn stored() {
    BETWEEN_STORES.with(|hook| {
        if let Some(hook) = hook.borrow_mut().as_mut() {
            hook();
        }
    });
}

/// Nothing outside the tests.
#[cfg(not(test))]
const fn stored() {}

/// Where a copy loads a section's words: the section itself, or a test's
/// source that runs the writer between loads.
pub trait WordSource {
    /// How many words it holds.
    fn word_count(&self) -> usize;

    /// The word at `index` loaded with `order`; zero past the end.
    fn load(&self, index: usize, order: Ordering) -> u64;
}

impl WordSource for [AtomicU64] {
    fn word_count(&self) -> usize {
        self.len()
    }

    fn load(&self, index: usize, order: Ordering) -> u64 {
        self.get(index).map_or(0, |word| word.load(order))
    }
}

/// A section's words copied while its writer may run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copied {
    /// The image: every word, with `start_end`, `written` and `reserved`
    /// as the copy loaded them in order, and each panic slot's sequence
    /// word as loaded before the words.
    pub image: Vec<u64>,
    /// Each panic slot's sequence word as loaded after the words; empty
    /// when the image's layout does not parse.
    pub slots_after: Vec<u64>,
}

impl Copied {
    /// The image's bytes, little-endian, as a dump's file holds them.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        self.image
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect()
    }
}

/// Copies a section's words from `source` while its writer may run.
pub fn copy<S: WordSource + ?Sized>(source: &S) -> Copied {
    let start_end = source.load(START_END, Ordering::Acquire);
    let written = source.load(WRITTEN, Ordering::Acquire);
    let magic = source.load(0, Ordering::Relaxed);
    let layout = Layout::of(magic, start_end, source.word_count()).ok();
    let seqs: Vec<usize> = layout.map_or_else(Vec::new, |layout| layout.slot_seqs());
    let before: Vec<u64> = seqs
        .iter()
        .map(|&seq| source.load(seq, Ordering::Acquire))
        .collect();
    let mut image: Vec<u64> = (0..source.word_count())
        .map(|index| source.load(index, Ordering::Relaxed))
        .collect();
    fence(Ordering::Acquire);
    let reserved = source.load(RESERVED, Ordering::Relaxed);
    let slots_after = seqs
        .iter()
        .map(|&seq| source.load(seq, Ordering::Relaxed))
        .collect();
    let loaded = [
        (START_END, start_end),
        (WRITTEN, written),
        (RESERVED, reserved),
    ];
    for (index, value) in loaded.into_iter().chain(seqs.into_iter().zip(before)) {
        if let Some(word) = image.get_mut(index) {
            *word = value;
        }
    }
    Copied { image, slots_after }
}
