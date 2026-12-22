//! The recorder's tests: where its counts run out, a failure's text, and
//! its checkpoints' count and root part.

use std::num::NonZeroU32;

use super::log::{Lost, THREADS, cut_why, give, lose, next_thread};
use super::*;

/// A sink that takes every line.
struct Taking;

impl Sink for Taking {
    fn append(&mut self, line: Offered<'_>) -> Appended {
        Appended::Written {
            at: Placed::NotInRing,
            took: u64::try_from(line.text().len()).unwrap(),
        }
    }

    fn append_last(&mut self, lines: &[NumberedLine<'_>]) -> Appended {
        Appended::Written {
            at: Placed::NotInRing,
            took: lines
                .iter()
                .map(|line| u64::try_from(line.text.len()).unwrap())
                .sum(),
        }
    }

    fn abandon(&mut self) {}

    fn window(&self) -> Window {
        Window::Whole
    }

    fn losses(&self) -> Losses {
        Losses::Counted
    }
}

fn writing() -> Writing {
    Writing {
        sink: Box::new(Taking),
        next: NonZeroU64::MIN,
        lost: 0,
        written_at: None,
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
    assert!(matches!(
        lose(&mut writing, Lost::Sink),
        Err(StopWhy::Failed(_))
    ));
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
    assert!(matches!(log.next_object(), Minted::Next(thread, _) if thread == number));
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

/// The bytes left before a checkpoint is due, failing a test where the
/// count is not counting.
fn left(recorder: &Recorder) -> u64 {
    match recorder.checkpoint_due() {
        Checkpoints::Counting(left) => left.get(),
        other @ (Checkpoints::Due(_) | Checkpoints::Never) => panic!("not counting: {other:?}"),
    }
}

/// The checkpoint due, failing a test where none is.
fn due(recorder: &Recorder) -> DueCheckpoint<'_> {
    match recorder.checkpoint_due() {
        Checkpoints::Due(due) => due,
        other @ (Checkpoints::Counting(_) | Checkpoints::Never) => panic!("none due: {other:?}"),
    }
}

/// Writes lines until a checkpoint is due.
fn fill(recorder: &Recorder) {
    loop {
        match recorder.checkpoint_due() {
            Checkpoints::Counting(_) => recorder.write_clock(7),
            Checkpoints::Due(due) => break due.later(),
            Checkpoints::Never => panic!("no checkpoint will be due"),
        }
    }
}

/// A checkpoint is due once the sink took half its window, counted from
/// the end of the log's start in the bytes it reports, and not before; a
/// blob kept outside the sink counts nothing; the root part's line starts
/// the count again, so the next is due half a window after it.
#[test]
fn a_checkpoint_is_due_at_half_the_window_and_a_root_part_restarts_the_count() {
    let memory = windowed(1000);
    let recorder = memory.recorder;
    let start = taken(&memory);
    while taken(&memory) - start < 500 {
        assert_eq!(
            left(recorder),
            500 - u64::try_from(taken(&memory) - start).unwrap()
        );
        recorder.write_clock(7);
    }
    let state = Json::of(&serde_json::json!({"core": 1})).unwrap();
    assert!(due(recorder).write(state, Vec::new()).is_some());
    assert_eq!(left(recorder), 500);
    let at = taken(&memory);
    let Recorder::On(log) = recorder else {
        panic!("a memory recorder records");
    };
    assert!(matches!(log.store(&[0; 300]), BlobRef::Stored(_)));
    assert_eq!(
        left(recorder),
        500,
        "a blob outside the sink counts nothing"
    );
    while taken(&memory) < at + 500 {
        assert_eq!(
            left(recorder),
            500 - u64::try_from(taken(&memory) - at).unwrap()
        );
        recorder.write_clock(7);
    }
    due(recorder).later();
}

/// A ring's checkpoint falls due at half its capacity counted in the bytes
/// of its frames, a line's text padded to a word with the frame's words,
/// and a blob's frame too: counting the text alone came due after more
/// than half the ring was overwritten.
#[test]
fn a_rings_checkpoint_falls_due_at_half_its_capacity_in_frame_bytes() {
    let section: std::sync::Arc<[std::sync::atomic::AtomicU64]> = (0..4096)
        .map(|_| std::sync::atomic::AtomicU64::new(0))
        .collect();
    let (sink, store) = crate::ring::ring(std::sync::Arc::clone(&section), 1024).unwrap();
    let memory = crate::memory::Memory::teeing(
        LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        },
        Box::new(sink),
        Box::new(store),
    )
    .unwrap();
    let recorder = memory.recorder;
    let written = || crate::ring::copy(&*section).written().unwrap();
    let start = written();
    let half = left(recorder);
    assert!(half > 4096 * 8 / 4 && half < 4096 * 8 / 2, "{half}");
    let Recorder::On(log) = recorder else {
        panic!("a teeing recorder records");
    };
    assert!(matches!(log.store(&[1; 300]), BlobRef::Stored(_)));
    assert_eq!(
        left(recorder),
        half - (written() - start),
        "a blob's frame counts"
    );
    while written() - start < half {
        assert_eq!(left(recorder), half - (written() - start));
        recorder.write_clock(7);
    }
    due(recorder).later();
}

/// A stopped log has no checkpoint due, though one was due when it
/// stopped: a stop's count never comes due again.
#[test]
fn a_stopped_log_has_no_checkpoint_due() {
    let memory = windowed(1000);
    fill(memory.recorder);
    memory.recorder.quit();
    assert!(matches!(
        memory.recorder.checkpoint_due(),
        Checkpoints::Never
    ));
}

/// A failed attempt, its token dropped unwritten, starts the count again
/// at half the window, so the next turn makes no attempt; one put off
/// stays due.
#[test]
fn a_failed_attempt_is_tried_again_only_half_a_window_later() {
    let memory = windowed(1000);
    let recorder = memory.recorder;
    fill(recorder);
    due(recorder).later();
    drop(due(recorder));
    assert_eq!(left(recorder), 500);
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
        memory.recorder.write_clock(7);
    }
    assert!(matches!(
        memory.recorder.checkpoint_due(),
        Checkpoints::Never
    ));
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
            .spawn_scoped(scope, || recorder.write_clock(1))
            .unwrap()
            .join()
            .unwrap();
    });
    for _ in 0..3 {
        assert!(matches!(recorder.mint(), ObjectRef::Id { .. }));
    }
    let state = Json::of(&serde_json::json!({"core": [1, 2]})).unwrap();
    fill(recorder);
    let number = due(recorder).write(state.clone(), Vec::new()).unwrap();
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
            part: crate::line::Part::Root {
                threads,
                parts: Vec::new(),
                state,
            },
        })
    );
}

/// A clock that reads the time a test set.
struct At(u64);

impl verbatim_windows_calls::api::ClockApi for At {
    type Unread = std::convert::Infallible;

    fn now(&mut self) -> Result<u64, Self::Unread> {
        Ok(self.0)
    }
}

/// A thread's turns are opened by one value at a time, which a second ask
/// leaves in place, and are free again once it goes.
#[test]
fn a_thread_has_one_turns_at_a_time() {
    use verbatim_windows_calls::api::LiveTurns;
    let turns = || LiveTurns::of_thread(At(0), Carrier::of(unrecorded()));
    let first = turns().expect("the thread's first");
    assert!(turns().is_err(), "a second beside it");
    assert!(turns().is_err(), "a third, the second's ask over");
    std::thread::scope(|scope| {
        let other = scope.spawn(|| turns().is_ok());
        assert!(other.join().unwrap(), "another thread's own");
    });
    drop(first);
    assert!(turns().is_ok(), "free again");
}

/// A thread's timer is taken by one `take` line, whose time is the turn's,
/// and only once its due has come: a wake that came early reads the clock
/// and writes nothing.
#[test]
fn a_timers_wake_before_its_due_writes_no_line() {
    use crate::line::Take;
    use verbatim_windows_calls::api::{LiveTurns, Opened, Untaken};
    let memory = crate::memory::Memory::clocked(
        LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        },
        Box::new(|| 77),
    )
    .unwrap();
    let opened = |clock: u64| {
        let mut turns = LiveTurns::of_thread(At(clock), Carrier::of(memory.recorder)).unwrap();
        let mut woken = Untaken::<()>::due(50);
        let Ok(opened) = woken.open(&mut turns);
        opened.map(|opened| match opened {
            Opened::Timer(mut turn) => turn.next_time().unwrap(),
            Opened::Item((), _) => panic!("nothing was brought"),
        })
    };
    let timers = || {
        let lines = memory.log().unwrap().lines.into_iter();
        lines
            .filter(|line| matches!(line.line.kind, Kind::Take(Take::Timer { due: 50 })))
            .count()
    };
    let before = memory.log().unwrap().lines.len();
    assert_eq!(opened(49), None);
    assert_eq!(memory.log().unwrap().lines.len(), before, "no line at all");
    assert_eq!(opened(50), Some(77), "the line's own time");
    assert_eq!(timers(), 1);
}
