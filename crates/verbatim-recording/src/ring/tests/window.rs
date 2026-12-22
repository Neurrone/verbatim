//! A dump against the log its recorder wrote: at every lap position of a
//! few-frame ring, the loaded log keeps every whole line frame in the
//! window with its number and content, and counts exactly the numbers
//! overwritten below it lost.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use super::{CORE, section};
use crate::line::Kind;
use crate::load::{Dumped, Log, Numbered, load_dump};
use crate::memory::Memory;
use crate::recorder::testing::TestLines as _;
use crate::recorder::{Store, hash_of};
use crate::ring::layout::Layout;
use crate::ring::{FrameKind, RingStore, copy, parse, ring};

/// The test's ring's store, shared by the recorder and the test, which
/// stores a blob with no line after it, as a dump taken between a store
/// and the line naming it holds.
struct Shared(Arc<RingStore<Arc<[AtomicU64]>>>);

impl Store for Shared {
    fn put(&self, hash: crate::blob::Hash, part: &str, bytes: &[u8]) -> Result<u64, String> {
        self.0.put(hash, part, bytes)
    }
}

/// The start region's last line's number: the `process` and `thread`
/// lines.
const START: u64 = 2;

/// The cases the runs reached, so that the test shows it covered each.
type Seen = std::collections::BTreeSet<&'static str>;

/// The loaded log, and the numbers counted overwritten below the window
/// as their first and count, from `dumped`.
fn loaded(dumped: Dumped) -> (Log, bool, Option<(u64, u64)>) {
    match dumped {
        Dumped::FromStart(log) => (log, false, None),
        Dumped::NoWholeCheckpoint { log, overwritten }
        | Dumped::FromCheckpoint {
            log, overwritten, ..
        } => (
            log,
            true,
            overwritten.map(|skipped| (skipped.first.get(), skipped.count.get())),
        ),
    }
}

/// Writes `steps` steps: a clock line each, a blob before the first and every fifth after it, and
/// a lost line before every seventh; then, with `big`, a blob that fills
/// the ring.
fn write(memory: &Memory, store: &Shared, layout: Layout, steps: u64, big: bool) {
    for step in 1..=steps {
        if step % 5 == 1 {
            let bytes = step.to_le_bytes().repeat(3);
            store.put(hash_of(&bytes), "blob", &bytes).unwrap();
        }
        if step % 7 == 0 {
            memory.recorder.lost(NonZeroU64::MIN, "a test's ring");
        }
        memory.recorder.clock(step);
    }
    if big {
        let bytes = vec![7_u8; (layout.capacity - 5) * 8 - 32];
        store.put(hash_of(&bytes), "big", &bytes).unwrap();
    }
}

/// Runs `steps` steps over a ring of `words` and compares its dump with
/// the log the recorder wrote.
fn compare(words: usize, steps: u64, big: bool, seen: &mut Seen) {
    let what = format!("{words} words, {steps} steps, big {big}");
    let section = section(words);
    let (sink, store) = ring(Arc::clone(&section), 48).unwrap();
    let store = Shared(Arc::new(store));
    let memory = Memory::teeing(CORE, Box::new(sink), Box::new(Shared(Arc::clone(&store.0))));
    let memory = memory.unwrap();
    let begun = copy(&*section);
    let layout = Layout::of(begun.image[0], begun.image[1], begun.image.len()).unwrap();
    write(&memory, &store, layout, steps, big);
    let copied = copy(&*section);
    let frames = parse(&copied.image)
        .unwrap()
        .ring
        .iter()
        .filter(|frame| matches!(frame.kind, FrameKind::Line(_)))
        .count();
    let written = memory.log().unwrap();
    let (log, wrapped, hole) = loaded(load_dump(CORE, &copied.bytes()).unwrap());
    let last = written.lines.last().unwrap().n.get();
    let hole_end = hole.map_or(START, |(first, count)| {
        assert_eq!(first, START + 1, "{what}: the hole follows the start");
        first + count - 1
    });
    assert!(wrapped || hole.is_none(), "{what}: no hole from the start");
    assert!(hole_end <= last, "{what}: the hole past the last number");
    let expected: Vec<Numbered> = written
        .lines
        .iter()
        .filter(|line| line.n.get() <= START || line.n.get() > hole_end)
        .cloned()
        .collect();
    assert_eq!(log.lines, expected, "{what}: the window's lines");
    assert_eq!(
        log.lines.len() - 2,
        frames,
        "{what}: every whole line frame kept"
    );
    if wrapped && frames == 0 {
        assert_eq!(hole_end, last, "{what}: every line overwritten counted");
    }
    let first_kept = log.lines.get(2).map(|line| &line.line.kind);
    let cases = [
        ("from the start", !wrapped),
        ("only blobs overwritten", wrapped && hole.is_none()),
        (
            "one line overwritten",
            hole.is_some_and(|(_, count)| count == 1),
        ),
        (
            "lines overwritten",
            hole.is_some_and(|(_, count)| count > 1),
        ),
        (
            "begins at the recorder's gap",
            wrapped && matches!(first_kept, Some(Kind::Gap(_))),
        ),
        ("no line in the window", wrapped && frames == 0),
    ];
    seen.extend(
        cases
            .into_iter()
            .filter_map(|(case, reached)| reached.then_some(case)),
    );
}

#[test]
fn a_dump_keeps_every_whole_line_in_its_window_and_counts_exactly_the_overwritten() {
    let mut seen = Seen::default();
    // Rings of about three, four and six clock frames after a start
    // region and slots of a few hundred words.
    for ring_words in [40, 52, 76] {
        let probe = section(4096);
        let (sink, store) = ring(Arc::clone(&probe), 48).unwrap();
        drop(Memory::teeing(CORE, Box::new(sink), Box::new(store)).unwrap());
        let begun = copy(&*probe);
        let layout = Layout::of(begun.image[0], begun.image[1], begun.image.len()).unwrap();
        let words = layout.ring + ring_words;
        for steps in 0..60 {
            for big in [false, true] {
                compare(words, steps, big, &mut seen);
            }
        }
    }
    assert_eq!(seen.len(), 6, "{seen:?}");
}

#[test]
fn a_blob_frame_naming_another_line_is_refused() {
    for (big, after, reason) in [
        (false, 3, "a blob frame after line 3 follows line 4"),
        (
            true,
            1,
            "the window begins before the start region's line 2",
        ),
    ] {
        let section = section(1024);
        let (sink, store) = ring(Arc::clone(&section), 48).unwrap();
        let store = Shared(Arc::new(store));
        let shared = Box::new(Shared(Arc::clone(&store.0)));
        let memory = Memory::teeing(CORE, Box::new(sink), shared).unwrap();
        let begun = copy(&*section);
        let layout = Layout::of(begun.image[0], begun.image[1], begun.image.len()).unwrap();
        memory.recorder.clock(1);
        memory.recorder.clock(2);
        let bytes = if big {
            vec![7_u8; (layout.capacity - 5) * 8 - 32]
        } else {
            b"blob".to_vec()
        };
        store.put(hash_of(&bytes), "blob", &bytes).unwrap();
        let mut image = copy(&*section).image;
        assert!(load_dump(CORE, &super::bytes(&image)).is_ok(), "{reason}");
        // The newest frame, the blob's: its number word, third of its head.
        let end = image[super::WRITTEN] / 8;
        let count = super::frame_words(usize::try_from(image[layout.index(end - 1)]).unwrap());
        let first = end - u64::try_from(count.unwrap()).unwrap();
        image[layout.index(first + 2)] = after;
        let Err(crate::load::LoadError::Image { why, .. }) = load_dump(CORE, &super::bytes(&image))
        else {
            panic!("{reason}: refused");
        };
        assert!(why.contains(reason), "{why}");
    }
}
