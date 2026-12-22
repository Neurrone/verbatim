//! The ring's tests: a recorder's log read back from its ring's copy, a
//! wrap and the numbers it overwrote, images no writer leaves, and the panic slots.

mod sections;
pub(crate) mod tearing;
mod window;

use crate::recorder::route::Route;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::layout::{Layout, RESERVED, WRITTEN, frame_words};
use super::{Copied, Held, Input, Slot, copy, parse_slots, ring};
use crate::ids::LogId;
use crate::line::{
    Apartment, Backtrace, Clock, Header, Kind, PanicCatch, ProcessStart, Profile, ThreadRole,
    ThreadStart, VERSION, VideoStart, Windows,
};
use crate::load::{Dumped, LoadError, Log, load_dump};
use crate::recorder::testing::TestLines as _;
use crate::recorder::{Recorder, Sink, Store, Waits};
use crate::start::{CoreStart, FileRead, Start};
use crate::utf16::Utf16;

/// The log every test writes.
pub(crate) const CORE: LogId = LogId::Core {
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
};

/// A section of `words` zeros.
pub(crate) fn section(words: usize) -> Arc<[AtomicU64]> {
    (0..words).map(|_| AtomicU64::new(0)).collect()
}

fn header() -> Header {
    Header {
        version: VERSION,
        commit: "ring".to_owned(),
        profile: Profile::Debug,
        windows: Windows {
            build: 26300,
            revision: 1,
            display_version: Utf16::from("25H2"),
            uia_core: Utf16::from("1.0"),
        },
        frequency: NonZeroU64::MIN,
        offset: 0,
        video: VideoStart::None,
    }
}

/// A recorder over a ring of `words` words with slots of `slot_bytes`,
/// started with Core's settings as a blob, and its section.
fn traced(words: usize, slot_bytes: usize) -> (Recorder, Arc<[AtomicU64]>) {
    let section = section(words);
    let (sink, store) = ring(Arc::clone(&section), slot_bytes).unwrap();
    let clock = AtomicU64::new(1);
    let clock = Box::new(move || clock.fetch_add(1, Ordering::Relaxed));
    let recorder = started(CORE, Box::new(sink), Box::new(store), clock);
    (recorder, section)
}

/// A recorder of the log `id` into `sink` and `store`, its lines timed by
/// `clock`, started with settings as a blob.
fn started(
    id: LogId,
    sink: Box<dyn Sink>,
    store: Box<dyn Store>,
    clock: Box<dyn Fn() -> u64 + Send + Sync>,
) -> Recorder {
    Recorder::start(
        sink,
        store,
        id,
        &header(),
        ProcessStart {
            pid: NonZeroU32::MIN,
            image: Utf16::from("core.exe"),
            created: 1,
            start: Start::Core(CoreStart {
                arguments: Vec::new(),
                folder: Utf16::from("C:\\verbatim"),
                settings: FileRead::Blob(b"{\"rate\":100}".to_vec()),
                variables: Vec::new(),
            }),
        },
        ThreadStart {
            name: Some("core".to_owned()),
            role: ThreadRole::Named("core".to_owned()),
            apartment: Apartment::None,
        },
        clock,
    )
    .unwrap()
}

/// The section's dump loaded.
fn dumped(section: &[AtomicU64]) -> Result<Dumped, LoadError> {
    load_dump(CORE, &copy(section).bytes())
}

/// An image's bytes.
fn bytes(image: &[u64]) -> Vec<u8> {
    image.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// The image's layout.
fn layout(copy: &Copied) -> Layout {
    Layout::of(copy.image[0], copy.image[1], copy.image.len()).unwrap()
}

/// The numbers and kinds of a log's lines after its start.
fn after_start(log: &Log) -> Vec<(u64, Kind)> {
    log.lines
        .iter()
        .skip(2)
        .map(|numbered| (numbered.n.get(), numbered.line.kind.clone()))
        .collect()
}

/// A panic caught on the recorder's thread.
fn panic(recorder: &Recorder) {
    recorder.panic(
        ("boom", "a.rs:1:1"),
        PanicCatch::Caught {
            edge: "a test".to_owned(),
        },
        || Backtrace::NotCaptured,
        Waits::ForTheLock,
    );
}

/// The loaded log's text of line `n`.
fn text_of(log: &Log, n: u64) -> Vec<u8> {
    let numbered = log.lines.iter().find(|line| line.n.get() == n).unwrap();
    numbered.line.text().unwrap().into_bytes()
}

/// The slots' panic and input numbers, and what each holds.
fn held(copy: &Copied) -> Vec<(u64, u64, Input)> {
    let slots = parse_slots(copy).unwrap();
    assert_eq!(slots.rejected, None);
    slots
        .slots
        .into_iter()
        .filter_map(|slot| match slot {
            Slot::Held(held) => Some((held.panic.get(), held.input.get(), held.content)),
            Slot::Empty | Slot::Torn => None,
        })
        .collect()
}

#[test]
fn a_ring_loads_as_the_log_its_recorder_wrote() {
    let (recorder, section) = traced(4096, 1024);
    let stamped = recorder.send(Route::CoreInbox, 7_u32);
    recorder.clock(5);
    assert_eq!(recorder.take(stamped), 7);
    recorder.input();
    let Dumped::FromStart(log) = dumped(&section).unwrap() else {
        panic!("an unwrapped ring replays from its start");
    };
    assert_eq!(log.header, header());
    let kinds: Vec<&str> = log.lines.iter().map(|line| line.line.kind.name()).collect();
    assert_eq!(
        kinds,
        ["process", "thread", "send", "clock", "take", "take"]
    );
    let numbers: Vec<u64> = log.lines.iter().map(|line| line.n.get()).collect();
    assert_eq!(numbers, [1, 2, 3, 4, 5, 6]);
    // The settings' blob, stored before the header, is in the start region.
    assert_eq!(log.blobs.len(), 1);
}

/// A dump writes an unwrapped ring's image only up to the bytes written,
/// which loads as the whole image does; a wrapped ring's whole.
#[test]
fn a_dump_writes_an_unwrapped_rings_image_up_to_its_written_bytes() {
    let (recorder, section) = traced(4096, 1024);
    recorder.clock(5);
    let copied = copy(&*section);
    let used = copied.used();
    assert!(used.len() < copied.image.len() / 2, "{}", used.len());
    let whole = load_dump(CORE, &copied.bytes()).unwrap();
    assert_eq!(load_dump(CORE, &bytes(used)).unwrap(), whole);
    let (recorder, section) = traced(640, 64);
    for us in 1..=70 {
        recorder.clock(us);
    }
    let copied = copy(&*section);
    assert_eq!(copied.used().len(), copied.image.len(), "a wrapped ring");
    let (_, section) = traced(4096, 1024);
    let copied = copy(&*section);
    assert_eq!(
        load_dump(CORE, &bytes(copied.used())).unwrap(),
        load_dump(CORE, &copied.bytes()).unwrap(),
        "a ring with nothing past its start"
    );
}

#[test]
fn a_ring_before_its_start_is_in_or_abandoned_loads_nothing() {
    let section = section(512);
    let (mut sink, _store) = ring(Arc::clone(&section), 64).unwrap();
    let Err(LoadError::Image { why, .. }) = dumped(&section) else {
        panic!("a ring not begun is refused");
    };
    assert!(why.contains("not begun"), "{why}");
    crate::recorder::Sink::abandon(&mut sink);
    let Err(LoadError::Image { why, .. }) = dumped(&section) else {
        panic!("an abandoned ring is refused");
    };
    assert!(why.contains("abandoned"), "{why}");
}

#[test]
fn a_wrapped_ring_loads_its_window_after_the_overwritten_numbers() {
    let mut counted = Vec::new();
    for lines in 1..70_u64 {
        let (recorder, section) = traced(640, 64);
        for us in 1..=lines {
            recorder.clock(us);
        }
        let (log, overwritten) = match dumped(&section).unwrap() {
            Dumped::FromStart(log) => (log, None),
            Dumped::NoWholeCheckpoint { log, overwritten }
            | Dumped::FromCheckpoint {
                log, overwritten, ..
            } => (log, overwritten),
        };
        let kinds = after_start(&log);
        if let Some(overwritten) = overwritten {
            assert_eq!(overwritten.first.get(), 3, "after the start region");
            assert_eq!(
                kinds[0].0,
                3 + overwritten.count.get(),
                "the window's first line follows the numbers counted"
            );
            counted.push(overwritten.count.get());
        } else {
            assert_eq!(kinds.len(), usize::try_from(lines).unwrap());
        }
        let mut last = None;
        for (n, kind) in &kinds {
            let Kind::Clock(Clock { us }) = kind else {
                panic!("only clock lines follow: {kind:?}");
            };
            assert_eq!(*n, 2 + us, "line {n} is the clock line written as it");
            last = Some(*us);
        }
        assert_eq!(
            last,
            Some(lines),
            "the window ends at the last line written"
        );
    }
    assert!(counted.contains(&1), "one number overwritten: {counted:?}");
    assert!(counted.iter().any(|&count| count > 1), "more: {counted:?}");
}

/// A window that lost a clone's `copy` line still says which object each
/// later line of the clone is about, and which reference was released: a
/// `release` names both.
#[test]
fn a_window_without_a_clones_copy_names_its_object() {
    use crate::line::{Release, Typed};
    use verbatim_model::Pid;
    use verbatim_windows_calls::api::{ProcessApi, Recorded};

    let (recorder, section) = traced(640, 64);
    let recorder: &'static Recorder = Box::leak(Box::new(recorder));
    let mut api = Recorded::new(crate::api_tests::Fake, recorder);
    let process = api.open(&Pid::of::<1>()).unwrap().unwrap();
    let clone = process.clone();
    for us in 0..70 {
        recorder.clock(us);
    }
    api.created(&clone).unwrap().unwrap();
    drop(clone);
    let (Dumped::NoWholeCheckpoint { log, .. } | Dumped::FromCheckpoint { log, .. }) =
        dumped(&section).unwrap()
    else {
        panic!("a wrapped ring");
    };
    let object = process.id().unwrap();
    let mut named = Vec::new();
    for (_, kind) in after_start(&log) {
        assert!(!matches!(kind, Kind::Copy(_)), "the copy is overwritten");
        if let Kind::Typed(Typed(call)) = kind {
            named.push(format!("{:?}", call.objects()));
        } else if let Kind::Release(release) = kind {
            named.push(format!("{release:?}"));
        }
    }
    let released = Release {
        reference: "r1.2".parse().unwrap(),
        object,
    };
    assert_eq!(named, [format!("{:?}", [object]), format!("{released:?}")]);
}

#[test]
fn a_wrapped_window_may_begin_at_the_recorders_own_gap() {
    let mut began_at_a_gap = 0;
    for lines in 1..90_u64 {
        let (recorder, section) = traced(640, 64);
        // Each clock line's number, as the recorder gives it: a lost line
        // before every seventh, then the gap that counts it.
        let mut numbers = std::collections::BTreeMap::new();
        let mut next = 3;
        for us in 1..=lines {
            if us % 7 == 0 {
                recorder.lost(NonZeroU64::MIN, "a test's ring");
                next += 2;
            }
            recorder.clock(us);
            numbers.insert(us, next);
            next += 1;
        }
        let copied = copy(&*section);
        let window = super::parse(&copied.image).unwrap();
        let first = window.ring.first().map(|frame| frame.bytes.clone());
        if !window.from_start && first.is_some_and(|text| text.windows(4).any(|w| w == b"\"gp\"")) {
            began_at_a_gap += 1;
        }
        let log = match load_dump(CORE, &copied.bytes()).unwrap() {
            Dumped::FromStart(log)
            | Dumped::NoWholeCheckpoint { log, .. }
            | Dumped::FromCheckpoint { log, .. } => log,
        };
        let mut last = None;
        for (n, kind) in after_start(&log) {
            if let Kind::Clock(Clock { us }) = kind {
                assert_eq!(n, numbers[&us], "{lines} lines: clock {us}");
                last = Some(us);
            } else {
                assert!(
                    matches!(kind, Kind::Gap(_)),
                    "only clock and gap lines: {kind:?}"
                );
            }
        }
        assert_eq!(last, Some(lines));
    }
    assert!(began_at_a_gap > 0, "no window began at the recorder's gap");
}

#[test]
fn a_line_longer_than_the_ring_is_lost_as_a_gap() {
    let (recorder, section) = traced(640, 64);
    let stamped = recorder.send(Route::CoreInbox, "x".repeat(8192));
    recorder.take(stamped);
    let Dumped::FromStart(log) = dumped(&section).unwrap() else {
        panic!("no frame was overwritten");
    };
    let kinds: Vec<(u64, &str)> = log
        .lines
        .iter()
        .map(|line| (line.n.get(), line.line.kind.name()))
        .collect();
    assert_eq!(
        kinds,
        [(1, "process"), (2, "thread"), (4, "gap"), (5, "take")]
    );
}

#[test]
fn a_writer_stopped_after_reserving_hides_the_bytes_it_claimed() {
    let (recorder, section) = traced(640, 64);
    for us in 1..=5 {
        recorder.clock(us);
    }
    let mut copy = copy(&*section);
    let written = copy.image[WRITTEN];
    let one = u64::try_from(frame_words(text_of_clock_len(&section)).unwrap() * 8).unwrap();
    // A frame claimed past `written`, its `written` never stored: the
    // bytes it claimed overwrote the oldest frames but the newest two.
    copy.image[RESERVED] = written + layout(&copy).capacity_bytes() - 2 * one - 8;
    let Dumped::NoWholeCheckpoint { log, overwritten } =
        load_dump(CORE, &bytes(&copy.image)).unwrap()
    else {
        panic!("the claimed bytes overwrote the oldest frames");
    };
    let numbers: Vec<u64> = after_start(&log).iter().map(|(n, _)| *n).collect();
    assert_eq!(numbers, [6, 7], "the newest two lines");
    let overwritten = overwritten.unwrap();
    assert_eq!(
        (overwritten.first.get(), overwritten.count.get()),
        (3, 3),
        "lines 3 to 5 overwritten"
    );
}

/// The length of the newest frame's bytes in `section`.
fn text_of_clock_len(section: &[AtomicU64]) -> usize {
    let copy = copy(section);
    let end = copy.image[WRITTEN] / 8;
    usize::try_from(copy.image[layout(&copy).index(end - 1)]).unwrap()
}

#[test]
fn an_image_no_writer_leaves_is_refused() {
    let (recorder, section) = traced(640, 64);
    for us in 1..=3 {
        recorder.clock(us);
    }
    let copy = copy(&*section);
    let layout = layout(&copy);
    let end = copy.image[WRITTEN] / 8;
    let last = layout.index(end - 1);
    let count = frame_words(usize::try_from(copy.image[last]).unwrap()).unwrap();
    let first = layout.index(end - u64::try_from(count).unwrap());
    let start_len = usize::try_from(copy.image[4 + 3]).unwrap();
    let start_tail = 4 + 4 + start_len.div_ceil(8);
    let broken: [(&str, usize, u64, &str); 9] = [
        ("the magic word", 0, 1, "not a ring of layout"),
        ("start_end, not a word", 1, 13, "not a word"),
        (
            "written, not a word",
            WRITTEN,
            copy.image[WRITTEN] + 1,
            "not a writer's",
        ),
        ("reserved below written", RESERVED, 0, "not a writer's"),
        (
            "a head's length",
            first + 3,
            copy.image[first + 3] + 8,
            "its end",
        ),
        ("an end's length", last, copy.image[last] + 8, ""),
        (
            "a start frame's end",
            start_tail,
            copy.image[start_tail] + 1,
            "then",
        ),
        ("the sequence breaks", first, 9, "is followed by"),
        ("a frame of no kind", first + 1, 7, "has kind 7"),
    ];
    for (what, index, value, reason) in broken {
        let mut image = copy.image.clone();
        image[index] = value;
        let Err(LoadError::Image { why, .. }) = load_dump(CORE, &bytes(&image)) else {
            panic!("{what} is refused");
        };
        assert!(why.contains(reason), "{what}: {why}");
    }
    let mut image = copy.image.clone();
    image[first + 4] = 0x0102_0304_0506_0708;
    assert!(
        load_dump(CORE, &bytes(&image)).is_err(),
        "garbage in a line"
    );
    assert!(
        matches!(
            load_dump(CORE, &copy.bytes()[1..]),
            Err(LoadError::Image { .. })
        ),
        "a torn word"
    );
}

#[test]
fn a_panic_line_names_its_threads_last_input_and_its_slot_holds_it() {
    let (recorder, section) = traced(4096, 1024);
    panic(&recorder);
    let stamped = recorder.send(Route::CoreInbox, 1_u32);
    recorder.take(stamped);
    recorder.clock(9);
    panic(&recorder);
    let Dumped::FromStart(log) = dumped(&section).unwrap() else {
        panic!("no frame was overwritten");
    };
    let panics: Vec<(u64, Option<NonZeroU64>)> = log
        .lines
        .iter()
        .filter_map(|line| {
            let Kind::Panic(panic) = &line.line.kind else {
                return None;
            };
            Some((line.n.get(), panic.input))
        })
        .collect();
    assert_eq!(panics, [(3, None), (7, NonZeroU64::new(5))]);
    let copy = copy(&*section);
    assert_eq!(
        held(&copy),
        [(7, 5, Input::Copied(text_of(&log, 5)))],
        "a panic with no input fills no slot"
    );
    let slots = parse_slots(&copy).unwrap();
    assert_eq!(
        slots.slots[0],
        Slot::Held(Held {
            panic: NonZeroU64::new(7).unwrap(),
            input: NonZeroU64::new(5).unwrap(),
            content: Input::Copied(text_of(&log, 5)),
        })
    );
    assert!(slots.slots[1..].iter().all(|slot| *slot == Slot::Empty));
}

#[test]
fn the_ninth_panic_overwrites_the_oldest_slot() {
    let (recorder, section) = traced(8192, 1024);
    for _ in 0..9 {
        recorder.input();
        panic(&recorder);
    }
    let numbers: Vec<(u64, u64)> = held(&copy(&*section))
        .into_iter()
        .map(|(panic, input, _)| (panic, input))
        .collect();
    // Each turn's `take` and `panic` lines are 3 and 4, 5 and 6, and on.
    assert_eq!(
        numbers,
        [
            (20, 19),
            (6, 5),
            (8, 7),
            (10, 9),
            (12, 11),
            (14, 13),
            (16, 15),
            (18, 17)
        ]
    );
}

#[test]
fn a_slot_marks_an_overwritten_or_too_long_input_and_keeps_its_numbers() {
    let (recorder, section) = traced(640, 64);
    recorder.input();
    let clocks = 80;
    for us in 1..=clocks {
        recorder.clock(us);
    }
    panic(&recorder);
    let stamped = recorder.send(Route::CoreInbox, 1_u32);
    recorder.take(stamped);
    panic(&recorder);
    assert_eq!(
        held(&copy(&*section)),
        [
            (clocks + 4, 3, Input::Overwritten),
            (clocks + 7, clocks + 6, Input::TooLong)
        ]
    );
}

#[test]
fn a_slot_torn_by_the_copy_or_past_its_bounds_is_not_read() {
    let (recorder, section) = traced(4096, 1024);
    for _ in 0..3 {
        recorder.input();
        panic(&recorder);
    }
    let copy = copy(&*section);
    let slot = |k: usize| layout(&copy).slot(k).unwrap();
    let mut moved = copy.clone();
    moved.slots_after[1] += 2;
    let slots = parse_slots(&moved).unwrap();
    assert!(matches!(slots.slots[0], Slot::Held(_)));
    assert_eq!(slots.slots[1], Slot::Torn, "a sequence word that moved");
    let mut odd = copy.clone();
    odd.image[slot(2)] += 1;
    odd.slots_after[2] += 1;
    assert_eq!(
        parse_slots(&odd).unwrap().slots[2],
        Slot::Torn,
        "an odd one"
    );
    let mut long = copy.clone();
    long.image[slot(1) + 4] = 1024;
    let slots = parse_slots(&long).unwrap();
    assert_eq!(slots.slots.len(), 1, "the slots stop at the first refused");
    assert_eq!(slots.rejected.map(|(k, _)| k), Some(1));
    let mut later = copy.clone();
    later.image[slot(0) + 2] = later.image[slot(0) + 1];
    let slots = parse_slots(&later).unwrap();
    assert!(slots.slots.is_empty(), "an input that does not come before");
    assert!(slots.rejected.is_some());
}
