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
//!
//! A [`RingReader`] reads a range of the frames' bytes by the same rule:
//! `written` (acquire), the range's words up to it (relaxed), an acquire
//! fence, then `reserved`, and gives only the bytes above `reserved` less
//! the capacity.
//!
//! A process learns from its copier's [`Position`] that the ring was overwritten
//! past it, and only where the copier has still to read what is gone (Claude,
//! 2026-12-22). The copier moves its position to a range's end before it reads
//! the range, then issues a sequentially consistent fence; the process loads
//! `reserved`, issues such a fence, and only then loads the position. So
//! either the process sees the move, or the copier's check sees the `reserved`
//! the process saw, and drops the range.
//!
//! A `loom` model checks these orderings: the frame's (a copy that loaded
//! `written` holds the frame whole; one that loaded a frame's word loads
//! its `reserved`), the panic slot's (a slot whose sequence word did not
//! move holds what that sequence wrote), the range read's (what it gives
//! while a frame laps it is the ring's bytes at their places) and the
//! position's (a range told as overwritten is not read whole). It runs with
//! `RUSTFLAGS="--cfg loom" cargo test -p verbatim-recording --lib --release
//! --target-dir target/loom ring::words`; under `cfg(loom)` the model's
//! atomics and fences stand in for std's through [`Atomic`] and
//! [`WordSource::acquire`], and this module is the only one that names
//! `loom`. `cargo xtask ci` does not run it.

use std::marker::PhantomData;
use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering, fence};

use super::layout::{HEADER_WORDS, Layout, MIN_RING_WORDS, RESERVED, START_END, WRITTEN};

/// A word the writer stores and its fence: std's, or `loom`'s in the
/// model.
pub(super) trait Atomic {
    /// The word loaded with `order`.
    fn load_with(&self, order: Ordering) -> u64;

    /// Stores `value` with `order`.
    fn store_with(&self, value: u64, order: Ordering);

    /// A fence of `order`.
    fn fence(order: Ordering);
}

impl Atomic for AtomicU64 {
    fn load_with(&self, order: Ordering) -> u64 {
        self.load(order)
    }

    fn store_with(&self, value: u64, order: Ordering) {
        self.store(value, order);
    }

    fn fence(order: Ordering) {
        fence(order);
    }
}

/// A ring's words, as its writer stores them.
pub(super) struct Words<W, A = AtomicU64> {
    words: W,
    word: PhantomData<fn() -> A>,
}

impl<W: AsRef<[A]>, A: Atomic> Words<W, A> {
    /// `words`, which hold zeros.
    pub(super) const fn new(words: W) -> Self {
        Self {
            words,
            word: PhantomData,
        }
    }

    /// The words.
    fn all(&self) -> &[A] {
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
            .map(|word| word.load_with(Ordering::Relaxed))
    }

    /// Stores `values` at their indexes, relaxed: the magic word and the
    /// start region, which no copy reads before [`Self::publish_start`].
    /// An index past the end is not stored; the writer's layout computes
    /// none.
    pub(super) fn put(&self, values: impl Iterator<Item = (usize, u64)>) {
        for (index, value) in values {
            if let Some(word) = self.all().get(index) {
                word.store_with(value, Ordering::Relaxed);
                stored();
            }
        }
    }

    /// Stores `start_end`, releasing the start region to a copy.
    pub(super) fn publish_start(&self, value: u64) {
        if let Some(word) = self.all().get(START_END) {
            word.store_with(value, Ordering::Release);
            stored();
        }
    }

    /// Writes one frame ending at absolute offset `end`, its words at
    /// their indexes, in the three ordered steps.
    pub(super) fn frame(&self, end: u64, values: impl Iterator<Item = (usize, u64)>) {
        if let Some(reserved) = self.all().get(RESERVED) {
            reserved.store_with(end, Ordering::Relaxed);
            stored();
        }
        A::fence(Ordering::Release);
        self.put(values);
        if let Some(written) = self.all().get(WRITTEN) {
            written.store_with(end, Ordering::Release);
            stored();
        }
    }

    /// Writes one panic slot, whose sequence word is at `seq`, ending it at
    /// the even `next`, with `values` at their indexes.
    pub(super) fn slot(&self, seq: usize, next: u64, values: impl Iterator<Item = (usize, u64)>) {
        let Some(word) = self.all().get(seq) else {
            return;
        };
        word.store_with(next.wrapping_sub(1), Ordering::Relaxed);
        stored();
        A::fence(Ordering::Release);
        self.put(values);
        word.store_with(next, Ordering::Release);
        stored();
    }
}

#[cfg(test)]
thread_local! {
    /// What a test runs after each store the writer makes, on the
    /// writer's thread: a whole copy, for the tear test, or a copier's look.
    /// No product code sets it.
    pub(crate) static BETWEEN_STORES: std::cell::RefCell<Option<Box<dyn FnMut()>>> =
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

    /// The copy's acquire fence: std's, or the model's in the `loom` test.
    fn acquire(&self) {
        fence(Ordering::Acquire);
    }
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
    /// word as loaded before the words. While the ring had not wrapped, the
    /// words past `written` are zeros, never loaded: no frame the copy keeps
    /// is there.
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

    /// `written`, as the copy loaded it before the words; none in an image
    /// too short to hold a ring's header.
    #[must_use]
    pub fn written(&self) -> Option<u64> {
        self.image.get(WRITTEN).copied()
    }

    /// `reserved`, as the copy loaded it after the words; none in an image
    /// too short to hold a ring's header.
    #[must_use]
    pub fn reserved(&self) -> Option<u64> {
        self.image.get(RESERVED).copied()
    }

    /// The words a dump writes: the header, the start region, the panic
    /// slots and the ring up to `max(written, reserved)`, while the ring
    /// has not wrapped; the whole image once it has, or when its layout
    /// does not parse. The loader reads either as it reads the whole
    /// image: the ring's capacity it derives from the shorter image still
    /// holds every byte written, so no offset wraps.
    #[must_use]
    pub fn used(&self) -> &[u64] {
        let whole = self.image.as_slice();
        let (Some(&magic), Some(&start_end), Some(written), Some(reserved)) = (
            whole.first(),
            whole.get(START_END),
            self.written(),
            self.reserved(),
        ) else {
            return whole;
        };
        let Ok(layout) = Layout::of(magic, start_end, whole.len()) else {
            return whole;
        };
        let end = layout.reached(written.max(reserved), whole.len());
        whole.get(..end).unwrap_or(whole)
    }
}

impl Layout {
    /// How many of a section's `len` words come before the end of the ring's
    /// bytes, written up to the absolute offset `reached`: all of them once
    /// the ring has wrapped.
    fn reached(&self, reached: u64, len: usize) -> usize {
        if reached >= self.capacity_bytes() {
            return len;
        }
        let ring_words = usize::try_from(reached.div_ceil(8))
            .unwrap_or(usize::MAX)
            .max(MIN_RING_WORDS);
        self.ring.saturating_add(ring_words).min(len)
    }
}

/// Copies a section's words from `source` while its writer may run: those
/// up to `written` while the ring has not wrapped, since a section is 64 MiB
/// however little it holds.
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
    let len = source.word_count();
    let end = layout
        .as_ref()
        .map_or(len, |layout| layout.reached(written, len));
    let mut image = vec![0_u64; len];
    for (index, word) in image.iter_mut().enumerate().take(end) {
        *word = source.load(index, Ordering::Relaxed);
    }
    source.acquire();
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

/// A run of a ring's bytes, read while its writer may run and found not
/// overwritten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    /// The place of its first byte: past the place asked for when the bytes
    /// there were overwritten before they were read safely.
    pub at: u64,
    /// The bytes, a whole number of words.
    pub bytes: Vec<u8>,
}

/// Reads the ring's bytes in `source` from the place `from`, a whole number of
/// words, to the newest whole frame's end, or `most` bytes on where that comes
/// first, giving those that no writer had begun to overwrite.
fn read<S: WordSource + ?Sized>(source: &S, layout: &Layout, from: u64, most: u64) -> Piece {
    let written = source.load(WRITTEN, Ordering::Acquire);
    let to = written.min(from.saturating_add(most));
    // What is overwritten already is not read.
    let from = from.max(layout.overwritten(written));
    let words: Vec<u64> = (from / 8..to / 8)
        .map(|at| source.load(layout.index(at), Ordering::Relaxed))
        .collect();
    source.acquire();
    let reserved = source.load(RESERVED, Ordering::Relaxed);
    let at = from.max(layout.overwritten(reserved));
    let bytes = (from / 8..)
        .zip(words)
        .filter(|&(place, _)| place >= at / 8)
        .flat_map(|(_, word)| word.to_le_bytes())
        .collect();
    Piece { at, bytes }
}

/// How far a copier, which alone moves it, has read its ring, or is reading it.
pub(crate) struct Position<A = AtomicU64>(A);

impl Position {
    /// A copier's that begins at the place `at`.
    pub(crate) const fn new(at: u64) -> Self {
        Self(AtomicU64::new(at))
    }

    /// The place, as its copier reads it.
    pub(crate) fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// [`read`] from `position` to the place `to`, where the position is before the
/// read begins.
fn read_on<S: WordSource + ?Sized, A: Atomic>(
    source: &S,
    layout: &Layout,
    position: &Position<A>,
    to: u64,
) -> Piece {
    let from = position.0.load_with(Ordering::Relaxed);
    position.0.store_with(to, Ordering::Relaxed);
    A::fence(Ordering::SeqCst);
    read(source, layout, from, to.saturating_sub(from))
}

/// `position`, and the place below which the ring may have been overwritten,
/// where that is past it: what lies between, its copier has yet to read.
fn passed<S: WordSource + ?Sized, A: Atomic>(
    source: &S,
    layout: &Layout,
    position: &Position<A>,
) -> Option<(u64, u64)> {
    let overwritten = layout.overwritten(source.load(RESERVED, Ordering::Relaxed));
    A::fence(Ordering::SeqCst);
    let read = position.0.load_with(Ordering::Relaxed);
    (overwritten > read).then_some((read, overwritten))
}

/// A begun ring's bytes, read while its writer runs, by its copier or by its
/// process's parent. It is made from the ring's words alone, so it can
/// reach neither the ring's lock nor the recorder's.
pub struct RingReader<W> {
    words: W,
    layout: Layout,
}

impl<W: Deref<Target: WordSource>> RingReader<W> {
    /// The reader of the ring in the section `words`.
    ///
    /// # Errors
    ///
    /// The section holds no ring, or one not begun or abandoned.
    pub fn of(words: W) -> Result<Self, String> {
        let start_end = words.load(START_END, Ordering::Acquire);
        let magic = words.load(0, Ordering::Relaxed);
        let layout = Layout::of(magic, start_end, words.word_count())?;
        Ok(Self { words, layout })
    }

    /// The start region's bytes, which no writer overwrites.
    #[must_use]
    pub fn start_region(&self) -> Vec<u8> {
        (HEADER_WORDS..self.layout.slots)
            .flat_map(|index| self.words.load(index, Ordering::Relaxed).to_le_bytes())
            .collect()
    }

    /// The place of the newest whole frame's end.
    #[must_use]
    pub fn newest(&self) -> u64 {
        self.words.load(WRITTEN, Ordering::Acquire)
    }

    /// The place below which the ring's bytes may have been overwritten.
    #[cfg(test)]
    pub(crate) fn overwritten(&self) -> u64 {
        let reserved = self.words.load(RESERVED, Ordering::Relaxed);
        self.layout.overwritten(reserved)
    }

    /// Reads from the place `from`, a whole number of words, towards the
    /// newest whole frame, at most `most` bytes.
    #[must_use]
    pub fn read(&self, from: u64, most: u64) -> Piece {
        read(&*self.words, &self.layout, from, most)
    }

    /// Reads from its copier's `position`, a whole number of words, to the
    /// place `to`, moving it there first.
    pub(crate) fn read_on(&self, position: &Position, to: u64) -> Piece {
        read_on(&*self.words, &self.layout, position, to)
    }

    /// Its copier's `position`, and the place below which the ring may have
    /// been overwritten, where that is past it.
    pub(crate) fn passed(&self, position: &Position) -> Option<(u64, u64)> {
        passed(&*self.words, &self.layout, position)
    }
}

/// The `loom` model of the orderings, under `cfg(loom)` only.
#[cfg(loom)]
mod model {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    use loom::sync::atomic::{AtomicU64, fence};

    use super::super::layout::{
        HEADER_WORDS, Layout, MIN_SLOT_WORDS, RESERVED, WRITTEN, magic, word,
    };
    use super::{Atomic, Position, WordSource, Words, copy, passed, read, read_on};

    impl Atomic for AtomicU64 {
        fn load_with(&self, order: Ordering) -> u64 {
            self.load(order)
        }

        fn store_with(&self, value: u64, order: Ordering) {
            self.store(value, order);
        }

        fn fence(order: Ordering) {
            fence(order);
        }
    }

    impl WordSource for [AtomicU64] {
        fn word_count(&self) -> usize {
            self.len()
        }

        fn load(&self, index: usize, order: Ordering) -> u64 {
            self.get(index).map_or(0, |word| word.load(order))
        }

        fn acquire(&self) {
            fence(Ordering::Acquire);
        }
    }

    /// `len` words holding `values` at their indexes and zeros elsewhere.
    fn section(len: usize, values: &[(usize, u64)]) -> Arc<[AtomicU64]> {
        (0..len)
            .map(|index| {
                let value = values
                    .iter()
                    .find(|(at, _)| *at == index)
                    .map_or(0, |(_, value)| *value);
                AtomicU64::new(value)
            })
            .collect()
    }

    /// The model, its preemptions bounded as loom's guide advises.
    fn model(run: impl Fn() + Sync + Send + 'static) {
        let mut builder = loom::model::Builder::new();
        builder.preemption_bound = Some(3);
        builder.check(run);
    }

    /// A frame's two words written while a copy runs: a copy that loaded
    /// `written` at the frame's end holds both words; one that loaded
    /// either word holds the frame's `reserved`.
    #[test]
    fn a_copy_holds_a_frame_whole_or_its_reserved() {
        const END: u64 = 64;
        model(|| {
            let words = section(6, &[]);
            let writer = Arc::clone(&words);
            let thread = loom::thread::spawn(move || {
                Words::<_, AtomicU64>::new(writer).frame(END, [(4, 11), (5, 12)].into_iter());
            });
            let image = copy(&*words).image;
            thread.join().unwrap();
            if image[WRITTEN] == END {
                assert_eq!(image[4..6], [11, 12], "written, so whole");
            }
            if image[4] == 11 || image[5] == 12 {
                assert_eq!(image[RESERVED], END, "a word seen, so its reserved");
            }
        });
    }

    /// A frame written over a full ring's oldest two words while a range is
    /// read: each word given is the one written at its place, whether the
    /// read ended before the new frame, gave the frame, or left off what it
    /// overwrote.
    #[test]
    fn a_range_read_while_a_frame_laps_it_gives_each_places_own_word() {
        // The ring's words at places 0 to 9: a lap of eight, then the frame.
        const WORDS: [u64; 10] = [10, 11, 12, 13, 14, 15, 16, 17, 21, 22];
        model(|| {
            let layout = Layout::after_start(MIN_SLOT_WORDS, HEADER_WORDS, 60).unwrap();
            assert_eq!(layout.capacity, 8);
            let mut held = vec![(WRITTEN, 64), (RESERVED, 64)];
            held.extend((layout.ring..).zip(WORDS).take(8));
            let words = section(60, &held);
            let writer = Arc::clone(&words);
            let ring = layout.ring;
            let thread = loom::thread::spawn(move || {
                let values = [(ring, 21), (ring + 1, 22)].into_iter();
                Words::<_, AtomicU64>::new(writer).frame(80, values);
            });
            let piece = read(&*words, &layout, 0, u64::MAX);
            thread.join().unwrap();
            let first = usize::try_from(piece.at / 8).unwrap();
            let (given, _) = piece.bytes.as_chunks::<8>();
            let given: Vec<u64> = given.iter().map(|word| u64::from_le_bytes(*word)).collect();
            assert_eq!(given, WORDS[first..first + given.len()], "from {first}");
            assert!(given.len() >= 6, "what no frame overwrote is given");
        });
    }

    /// A frame written over a full ring's oldest two words while its copier
    /// reads the ring and its process looks: where the process is told that the
    /// ring was overwritten past the copier, the copier's own check found it.
    #[test]
    fn a_process_is_told_only_of_an_overrun_its_copier_meets() {
        model(|| {
            let layout = Layout::after_start(MIN_SLOT_WORDS, HEADER_WORDS, 60).unwrap();
            let words = section(60, &[(WRITTEN, 64), (RESERVED, 64)]);
            let position = Arc::new(Position(AtomicU64::new(0)));
            let (writer, copier) = (Arc::clone(&words), Arc::clone(&words));
            let moved = Arc::clone(&position);
            let writer = loom::thread::spawn(move || {
                Words::<_, AtomicU64>::new(writer).frame(80, std::iter::empty());
            });
            let copier = loom::thread::spawn(move || read_on(&*copier, &layout, &moved, 64));
            let told = passed(&*words, &layout, &position);
            writer.join().unwrap();
            let piece = copier.join().unwrap();
            if let Some(told) = told {
                assert_eq!(told, (0, 16), "told of the frame");
                assert_eq!(piece.at, 16, "the copier drops the range");
            }
        });
    }

    /// A panic slot written while a copy runs: a copy whose sequence word
    /// did not move holds what that sequence wrote, the zeros before or
    /// the slot's words after.
    #[test]
    fn a_copy_whose_slot_sequence_did_not_move_holds_that_sequence() {
        model(|| {
            let start = HEADER_WORDS;
            let len = start + 8 * MIN_SLOT_WORDS + 8;
            let header = [(0, magic(MIN_SLOT_WORDS)), (1, word(start * 8))];
            let words = section(len, &header);
            let layout = Layout::after_start(MIN_SLOT_WORDS, start, len).unwrap();
            let seq = layout.slot(0).unwrap();
            let writer = Arc::clone(&words);
            let thread = loom::thread::spawn(move || {
                let values = [(seq + 1, 21), (seq + 2, 22)].into_iter();
                Words::<_, AtomicU64>::new(writer).slot(seq, 2, values);
            });
            let copied = copy(&*words);
            thread.join().unwrap();
            let (before, after) = (copied.image[seq], copied.slots_after[0]);
            let held = &copied.image[seq + 1..seq + 3];
            match (before, after) {
                (0, 0) => assert_eq!(held, [0, 0], "unmoved before the write"),
                (2, 2) => assert_eq!(held, [21, 22], "unmoved after the write"),
                _ => {}
            }
        });
    }
}
