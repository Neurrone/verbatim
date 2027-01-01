//! The tear test: a copy whose word source runs the writer between two of
//! its word loads, at every load of a few-word ring, for the ring's frames
//! and for a panic slot. The copy must give only frames and slots that a
//! writer wrote whole.

use std::cell::{Cell, RefCell};
use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::{
    FrameKind, Held, Input, RingSink, Slot, WordSource, copy, parse, parse_slots, ring,
};
use super::section;
use crate::recorder::{Appended, InputLine, NumberedLine, Offered, Placed, Role, Sink};

/// A word source over a section that runs `writer` once, just before its
/// load numbered `at`.
pub(crate) struct Tearing<'a> {
    words: &'a [AtomicU64],
    loads: Cell<usize>,
    at: usize,
    writer: RefCell<Option<Box<dyn FnOnce() + 'a>>>,
}

impl<'a> Tearing<'a> {
    /// `words`, with `writer` run before load `at`.
    pub(crate) fn new(words: &'a [AtomicU64], at: usize, writer: Box<dyn FnOnce() + 'a>) -> Self {
        Self {
            words,
            loads: Cell::new(0),
            at,
            writer: RefCell::new(Some(writer)),
        }
    }
}

impl WordSource for Tearing<'_> {
    fn word_count(&self) -> usize {
        self.words.len()
    }

    fn load(&self, index: usize, order: Ordering) -> u64 {
        if self.loads.get() == self.at
            && let Some(writer) = self.writer.borrow_mut().take()
        {
            writer();
        }
        self.loads.set(self.loads.get() + 1);
        self.words.load(index, order)
    }
}

/// Line `n`'s text, of a length that varies with `n`.
fn text(n: u64) -> Vec<u8> {
    let pad = "x".repeat(usize::try_from(n % 5 * 3).unwrap());
    format!("line {n:03}{pad}\n").into_bytes()
}

pub(crate) type Ring = RingSink<Arc<[AtomicU64]>>;

/// Writes line `n` in `role`, giving where it went.
pub(crate) fn write(sink: &mut Ring, n: u64, role: Role) -> Placed {
    let text = text(n);
    let line = NumberedLine {
        n: NonZeroU64::new(n).unwrap(),
        role,
        text: &text,
    };
    let Appended::Written { at, .. } = sink.append(Offered::Line(line)) else {
        panic!("line {n} was not written");
    };
    at
}

/// A begun ring of `words` words with slots of `slot_bytes`, after its
/// header and lines 1 and 2.
pub(crate) fn begun(words: usize, slot_bytes: usize) -> (Ring, Arc<[AtomicU64]>) {
    let section = section(words);
    let (mut sink, _store) = ring(Arc::clone(&section), slot_bytes).unwrap();
    assert!(matches!(
        sink.append(Offered::Header(b"header\n")),
        Appended::Written { .. }
    ));
    write(&mut sink, 1, Role::Other);
    write(&mut sink, 2, Role::Other);
    sink.begun();
    (sink, section)
}

/// A copy of `section` with `writer` run before load `at`, and how many
/// loads it made.
fn torn<'a>(
    section: &'a [AtomicU64],
    at: usize,
    writer: Box<dyn FnOnce() + 'a>,
) -> (super::super::Copied, usize) {
    let tearing = Tearing::new(section, at, writer);
    let copied = copy(&tearing);
    (copied, tearing.loads.get())
}

#[test]
fn a_copy_torn_at_any_load_keeps_only_whole_frames() {
    // Lines written before the copy, and during it: one frame and a lap of a
    // ring not yet wrapped as the copy begins; then one frame, a lap, and
    // more than a lap of a ring of about three frames.
    for (before, during) in [(0, 1), (0, 4), (2, 1), (3, 3), (5, 7)] {
        let (_, loads) = {
            let (_sink, section) = begun(96, 48);
            torn(&section, usize::MAX, Box::new(|| {}))
        };
        for at in 0..=loads {
            let (mut sink, section) = begun(96, 48);
            for n in 3..3 + before {
                write(&mut sink, n, Role::Other);
            }
            let first = 3 + before;
            let writer = Box::new(move || {
                for n in first..first + during {
                    write(&mut sink, n, Role::Other);
                }
            });
            let (copied, _) = torn(&section, at, writer);
            // What a dump writes and loads: the image up to what it used.
            let window = parse(copied.used())
                .unwrap_or_else(|why| panic!("{before} and {during} torn at load {at}: {why}"));
            let lines: Vec<u64> = window
                .ring
                .iter()
                .map(|frame| {
                    let FrameKind::Line(n) = frame.kind else {
                        panic!("only lines were written");
                    };
                    assert_eq!(frame.bytes, text(n.get()), "torn at load {at}: line {n}");
                    n.get()
                })
                .collect();
            assert!(
                lines.windows(2).all(|pair| pair[1] == pair[0] + 1),
                "torn at load {at}: {lines:?}"
            );
            assert!(
                lines.last().is_none_or(|&last| last < first + during),
                "torn at load {at}: {lines:?}"
            );
        }
    }
}

#[test]
fn a_copy_torn_at_any_load_keeps_a_slot_whole_or_torn() {
    let held = |panic: u64, input: u64| {
        Slot::Held(Held {
            panic: NonZeroU64::new(panic).unwrap(),
            input: NonZeroU64::new(input).unwrap(),
            content: Input::Copied(text(input)),
        })
    };
    let ready = || {
        let (mut sink, section) = begun(216, 64);
        let at = write(&mut sink, 3, Role::Input);
        let input = InputLine {
            n: NonZeroU64::new(3).unwrap(),
            at,
        };
        for n in 4..12 {
            write(&mut sink, n, Role::Panic(Some(input)));
        }
        let at = write(&mut sink, 12, Role::Input);
        let input = InputLine {
            n: NonZeroU64::new(12).unwrap(),
            at,
        };
        (sink, section, input)
    };
    let (_, loads) = {
        let (_sink, section, _) = ready();
        torn(&section, usize::MAX, Box::new(|| {}))
    };
    let mut seen = [false; 3];
    for at in 0..=loads {
        let (mut sink, section, input) = ready();
        let writer = Box::new(move || {
            write(&mut sink, 13, Role::Panic(Some(input)));
        });
        let (copied, _) = torn(&section, at, writer);
        let slots = parse_slots(&copied).unwrap();
        assert_eq!(slots.rejected, None, "torn at load {at}");
        let first = &slots.slots[0];
        let kept = [held(4, 3), held(13, 12), Slot::Torn]
            .iter()
            .position(|slot| slot == first)
            .unwrap_or_else(|| panic!("torn at load {at}: {first:?}"));
        seen[kept] = true;
        for (k, slot) in slots.slots.iter().enumerate().skip(1) {
            let panic = 4 + u64::try_from(k).unwrap();
            assert_eq!(*slot, held(panic, 3), "torn at load {at}: slot {k}");
        }
    }
    assert_eq!(
        seen, [true; 3],
        "the copy saw the slot before, after and torn"
    );
}

#[test]
fn a_copy_at_any_store_of_the_writer_keeps_only_whole_frames_and_slots() {
    use super::super::words::BETWEEN_STORES;
    use std::rc::Rc;

    let held = |panic: u64, input: u64| {
        Slot::Held(Held {
            panic: NonZeroU64::new(panic).unwrap(),
            input: NonZeroU64::new(input).unwrap(),
            content: Input::Copied(text(input)),
        })
    };
    // A ring whose eight slots hold panics 4 to 11 of input 3, and whose
    // line 12 is an input; then the writer's panic 13, which takes slot 0,
    // and lines that lap the ring.
    let ready = || {
        let (mut sink, section) = begun(216, 64);
        let at = write(&mut sink, 3, Role::Input);
        let input = InputLine {
            n: NonZeroU64::new(3).unwrap(),
            at,
        };
        for n in 4..12 {
            write(&mut sink, n, Role::Panic(Some(input)));
        }
        let at = write(&mut sink, 12, Role::Input);
        let input = InputLine {
            n: NonZeroU64::new(12).unwrap(),
            at,
        };
        (sink, section, input)
    };
    let writes = |sink: &mut Ring, input: InputLine| {
        write(sink, 13, Role::Panic(Some(input)));
        for n in 14..34 {
            write(sink, n, Role::Other);
        }
    };
    let stores = Rc::new(Cell::new(0_usize));
    {
        let (mut sink, _section, input) = ready();
        let counted = Rc::clone(&stores);
        BETWEEN_STORES.set(Some(Box::new(move || counted.set(counted.get() + 1))));
        writes(&mut sink, input);
        BETWEEN_STORES.set(None);
    }
    let mut seen = [false; 3];
    for at in 0..stores.get() {
        let (mut sink, section, input) = ready();
        let copied: Rc<RefCell<Option<super::super::Copied>>> = Rc::default();
        let (into, from, count) = (Rc::clone(&copied), Arc::clone(&section), Cell::new(0));
        BETWEEN_STORES.set(Some(Box::new(move || {
            if count.get() == at {
                *into.borrow_mut() = Some(copy(&*from));
            }
            count.set(count.get() + 1);
        })));
        writes(&mut sink, input);
        BETWEEN_STORES.set(None);
        let copied = copied.borrow_mut().take().unwrap();
        let window =
            parse(&copied.image).unwrap_or_else(|why| panic!("copied after store {at}: {why}"));
        for frame in &window.ring {
            let FrameKind::Line(n) = frame.kind else {
                panic!("only lines were written");
            };
            assert_eq!(
                frame.bytes,
                text(n.get()),
                "copied after store {at}: line {n}"
            );
        }
        let slots = parse_slots(&copied).unwrap();
        assert_eq!(slots.rejected, None, "copied after store {at}");
        let first = &slots.slots[0];
        let kept = [held(4, 3), held(13, 12), Slot::Torn]
            .iter()
            .position(|slot| slot == first)
            .unwrap_or_else(|| panic!("copied after store {at}: {first:?}"));
        seen[kept] = true;
    }
    // The writer's first store marks the slot torn, so no copy after a
    // store sees it as before.
    assert_eq!(
        seen,
        [false, true, true],
        "the copy saw the slot torn and after"
    );
}
