//! The recorder's tests: where its counts run out, a failure's text, and
//! its checkpoints' count and root part.

use std::num::NonZeroU32;

use super::log::{THREADS, cut_why, give, lose, next_thread};
use super::*;

/// A sink that takes every line.
struct Taking;

impl Sink for Taking {
    fn append(&mut self, _line: Offered<'_>) -> Appended {
        Appended::Written(Placed::NotInRing)
    }

    fn append_last(&mut self, _lines: &[NumberedLine<'_>]) -> Appended {
        Appended::Written(Placed::NotInRing)
    }

    fn abandon(&mut self) {}

    fn window(&self) -> Window {
        Window::Whole
    }
}

fn writing() -> Writing {
    Writing {
        sink: Box::new(Taking),
        next: NonZeroU64::MIN,
        lost: 0,
        threads: Vec::new(),
        stores: 1,
        checkpoints: None,
    }
}

fn log() -> Log {
    Log::new(
        (
            SERIALS.fetch_add(1, Ordering::Relaxed),
            LogId::Core {
                pid: NonZeroU32::MIN,
                generation: NonZeroU32::MIN,
            },
        ),
        Box::new(|| 0),
        Box::new(crate::memory::MemoryStore::default()),
        State::Stopped(StopWhy::Quit),
    )
}

#[test]
fn a_line_past_the_last_number_stops_recording() {
    let mut writing = writing();
    writing.next = NonZeroU64::MAX;
    assert!(matches!(
        give(&mut writing, "x\n", Role::Other),
        Err(StopWhy::Failed(_))
    ));
    assert!(matches!(lose(&mut writing), Err(StopWhy::Failed(_))));
}

#[test]
fn a_thread_past_the_last_number_is_given_none() {
    let last = usize::try_from(u32::MAX - 1).unwrap();
    assert_eq!(
        next_thread(last).map(|number| number.0.get()),
        Some(u32::MAX)
    );
    assert_eq!(next_thread(last + 1), None);
}

/// A `thread` line of the starting thread's.
fn starting() -> ThreadStart {
    ThreadStart {
        name: Some("main".to_owned()),
        role: ThreadRole::Named("main".to_owned()),
        apartment: Apartment::None,
    }
}

#[test]
fn an_object_past_the_last_id_is_refused() {
    let log = log();
    let mut writing = writing();
    let number = log.register(&mut writing, starting()).unwrap().unwrap();
    THREADS.with_borrow_mut(|threads| {
        let entry = threads
            .iter_mut()
            .find(|entry| entry.serial == log.serial)
            .unwrap();
        entry.objects = u32::MAX - 1;
    });
    assert!(matches!(log.next_object(), Minted::Id(id) if id.thread == number));
    assert!(matches!(log.next_object(), Minted::Full));
}

#[test]
fn a_failure_text_is_cut_at_a_character_edge() {
    let long = "é".repeat(WHY_LIMIT);
    let StopWhy::Failed(cut) = cut_why(&StopWhy::Failed(long)) else {
        panic!("a failure stays a failure");
    };
    assert_eq!(cut.len(), WHY_LIMIT);
    assert_eq!(
        cut_why(&StopWhy::Failed("short".to_owned())),
        StopWhy::Failed("short".to_owned())
    );
}

/// A Core log in memory whose sink's window is `bytes`.
fn windowed(bytes: u64) -> crate::memory::Memory {
    crate::memory::Memory::windowed(
        LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        },
        Window::Bytes(NonZeroU64::new(bytes).unwrap()),
    )
    .unwrap()
}

/// The bytes the sink took after the header.
fn taken(memory: &crate::memory::Memory) -> usize {
    let bytes = memory.bytes();
    let header = bytes.iter().position(|byte| *byte == b'\n').unwrap() + 1;
    bytes.len() - header
}

/// A checkpoint is due once the sink took half its window, its lines and
/// its blobs counted from the end of the log's start, and not before; the
/// root part's line starts the count again, so the next is due half a
/// window after it.
#[test]
fn a_checkpoint_is_due_at_half_the_window_and_a_root_part_restarts_the_count() {
    let memory = windowed(1000);
    let recorder = memory.recorder;
    assert!(!recorder.checkpoint_due());
    let start = taken(&memory);
    while taken(&memory) - start < 500 {
        assert!(
            !recorder.checkpoint_due(),
            "{} bytes",
            taken(&memory) - start
        );
        recorder.clock(7);
    }
    assert!(recorder.checkpoint_due());
    let state = Json::of(&serde_json::json!({"core": 1})).unwrap();
    assert!(recorder.root_part(state).is_some());
    assert!(!recorder.checkpoint_due());
    let at = taken(&memory);
    let Recorder::On(log) = recorder else {
        panic!("a memory recorder records");
    };
    assert!(matches!(log.store(&[0; 300]), BlobRef::Stored(_)));
    assert!(!recorder.checkpoint_due());
    while taken(&memory) + 300 < at + 500 {
        assert!(!recorder.checkpoint_due(), "{} bytes", taken(&memory) - at);
        recorder.clock(7);
    }
    assert!(recorder.checkpoint_due(), "a blob's bytes count");
}

/// A sink that keeps every line never makes a checkpoint due.
#[test]
fn a_sink_keeping_every_line_has_no_checkpoint_due() {
    let memory = crate::memory::Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    for _ in 0..100 {
        memory.recorder.clock(7);
    }
    assert!(!memory.recorder.checkpoint_due());
}

/// A root part holds every numbered thread's `thread` line in number
/// order, a thread that recorded unnamed among them, and the ids its own
/// thread minted; it loads back as written.
#[test]
fn a_root_part_holds_the_thread_table_and_its_threads_minted_ids() {
    let memory = windowed(1 << 20);
    let recorder = memory.recorder;
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                assert_eq!(
                    recorder.thread("reader", "pipe reader", Apartment::Mta),
                    Registered::Now
                );
            })
            .join()
            .unwrap();
        std::thread::Builder::new()
            .name("pool".to_owned())
            .spawn_scoped(scope, || recorder.clock(1))
            .unwrap()
            .join()
            .unwrap();
    });
    for _ in 0..3 {
        assert!(matches!(recorder.mint(), ObjectRef::Id(_)));
    }
    let state = Json::of(&serde_json::json!({"core": [1, 2]})).unwrap();
    let number = recorder.root_part(state.clone()).unwrap();
    let log = memory.log().unwrap();
    let threads: Vec<ThreadStart> = log
        .lines
        .iter()
        .filter_map(|numbered| {
            if let Kind::Thread(start) = &numbered.line.kind {
                Some(start.clone())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(threads.len(), 3);
    assert_eq!(threads[2].role, ThreadRole::Unnamed);
    assert_eq!(threads[2].name.as_deref(), Some("pool"));
    let part = log
        .lines
        .iter()
        .find(|numbered| numbered.n == number)
        .unwrap();
    assert_eq!(
        part.line.kind,
        Kind::Checkpoint(crate::line::Checkpoint {
            minted: 3,
            part: crate::line::Part::Root { threads, state },
        })
    );
}
