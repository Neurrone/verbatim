//! What a recorder writes, loses and stops at, as the loader reads it back.

use crate::recorder::route::Route;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use super::{
    Buffer, Recorded, Step, WRITTEN, core_id, header, json, kinds, load, main_thread, opened,
    outpost_id, pipe, process_start, recorder,
};
use crate::ids::{Dir, LogId, ThreadNo};
use crate::line::{
    Answer, Apartment, Backtrace, Gap, Kind, Leaves, Origin, Over, PanicCatch, Sent, StopWhy,
    Stopped, Take, ThreadRole,
};
use crate::load::Ending;
use crate::memory::MemoryStore;
use crate::raw::Raw;
use crate::recorder::testing::TestLines as _;
use crate::recorder::{
    Appended, Carrier, ObjectRef, Recorder, Registered, SpeechLines as _, Stamp, Stamped, Waits,
};

#[test]
fn a_recorded_process_reads_back_whole_and_in_order() {
    let core = core_id(10);
    let outpost = outpost_id(20);
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, Vec::new(), 100);
    let worker = {
        let recorder = recorder.clone();
        std::thread::spawn(move || {
            assert_eq!(
                recorder.thread("worker", "worker", Apartment::Mta),
                Registered::Now
            );
            assert_eq!(
                recorder.thread("worker", "worker", Apartment::Mta),
                Registered::Before
            );
            let element = recorder.mint();
            let answer = recorder.call(
                "IUIAutomation::GetFocusedElement",
                Vec::new,
                || 7_u32,
                |_| match element {
                    ObjectRef::Id { object, .. } => Raw::Object(object),
                    ObjectRef::Off => Raw::Null,
                },
            );
            assert_eq!(answer, 7);
            recorder.send(Route::WorkerToRoot, "done".to_owned())
        })
    };
    let done = worker.join().unwrap();
    assert!(matches!(done.stamp(), Stamp::Line(_)));
    assert_eq!(recorder.take(done), "done");
    recorder.pipe_send(pipe(outpost, Dir::ToChild, 1));
    let message = recorder.receive(pipe(outpost, Dir::ToCore, 1), 42_u32);
    recorder.clock(5);
    assert_eq!(recorder.take(message), 42);
    recorder.line(&Kind::Over(Over::Exit(Leaves::Quit)));
    recorder.quit();
    assert_eq!(recorder.stopped(), Some(StopWhy::Quit));
    recorder.clock(6);
    recorder.quit();

    let log = load(core, &bytes).unwrap();
    assert_eq!(
        kinds(&log),
        [
            (1, "process"),
            (2, "thread"),
            (3, "thread"),
            (4, "call"),
            (5, "answer"),
            (6, "send"),
            (7, "take"),
            (8, "send"),
            (9, "receive"),
            (10, "clock"),
            (11, "take"),
            (12, "over"),
            (13, "stopped"),
        ]
    );
    assert_eq!(log.ending, Ending::Unfinalized { torn: None });
    let line = |n: usize| &log.lines[n - 1].line;
    assert_eq!(
        line(7).kind,
        Kind::Take(Take::Line(NonZeroU64::new(6).unwrap()))
    );
    assert_eq!(
        line(11).kind,
        Kind::Take(Take::Line(NonZeroU64::new(9).unwrap()))
    );
    assert_eq!(
        line(5).kind,
        Kind::Answer(Answer {
            call: NonZeroU64::new(4).unwrap(),
            result: Raw::Object("o2.1".parse().unwrap()),
        })
    );
    let done = Sent::Hand {
        route: Route::WorkerToRoot,
        item: json(&"done".into()),
    };
    assert_eq!(line(6).kind, Kind::Send(done));
    let worker = Origin::Thread(ThreadNo(NonZeroU32::new(2).unwrap()));
    assert_eq!(
        [line(3).th, line(4).th, line(5).th, line(6).th],
        [worker; 4]
    );
    let times: Vec<u64> = log.lines.iter().map(|line| line.line.t).collect();
    assert!(times.is_sorted(), "{times:?}");
}

#[test]
fn a_recorder_that_is_off_writes_nothing_and_stamps_off() {
    let recorder = Recorder::off();
    assert_eq!(
        recorder.thread("a", "b", Apartment::Sta),
        Registered::NotRecording
    );
    assert_eq!(recorder.mint(), ObjectRef::Off);
    let item = recorder.send(Route::CoreInbox, 1_u8);
    assert_eq!(item.stamp(), Stamp::Off);
    assert_eq!(
        recorder.call(
            "x",
            || panic!("arguments read"),
            || 3,
            |_| panic!("answer read")
        ),
        3
    );
    assert_eq!(recorder.take(item), 1);
}

#[test]
fn a_lost_line_is_counted_in_a_gap_and_its_take_is_accepted() {
    let core = core_id(11);
    // The send is lost; the gap and the take are written.
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, opened(vec![Appended::Lost]), 0);
    let item = recorder.send(Route::CoreInbox, 1_u8);
    assert_eq!(item.stamp(), Stamp::Line(NonZeroU64::new(3).unwrap()));
    recorder.take(item);
    let log = load(core, &bytes).unwrap();
    assert_eq!(
        kinds(&log),
        [(1, "process"), (2, "thread"), (4, "gap"), (5, "take")]
    );
}

#[test]
fn a_lost_thread_line_leaves_the_thread_loadable_after_its_gap() {
    let core = core_id(40);
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, opened(vec![Appended::Lost]), 0);
    let worker = recorder.clone();
    std::thread::spawn(move || {
        assert_eq!(
            worker.thread("worker", "worker", Apartment::Mta),
            Registered::Now
        );
        worker.call("Get", Vec::new, || (), |()| Raw::Null);
    })
    .join()
    .unwrap();
    let log = load(core, &bytes).unwrap();
    assert_eq!(
        kinds(&log),
        [
            (1, "process"),
            (2, "thread"),
            (4, "gap"),
            (5, "call"),
            (6, "answer")
        ]
    );
    let worker = Origin::Thread(ThreadNo(NonZeroU32::new(2).unwrap()));
    assert_eq!(log.lines[3].line.th, worker);
}

#[test]
fn an_answer_to_a_lost_call_is_accepted_after_its_gap() {
    let core = core_id(41);
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, opened(vec![Appended::Lost]), 0);
    recorder.call("Get", Vec::new, || (), |()| Raw::Null);
    let log = load(core, &bytes).unwrap();
    assert_eq!(
        kinds(&log),
        [(1, "process"), (2, "thread"), (4, "gap"), (5, "answer")]
    );
    assert_eq!(
        log.lines[3].line.kind,
        Kind::Answer(Answer {
            call: NonZeroU64::new(3).unwrap(),
            result: Raw::Null,
        })
    );
}

#[test]
fn a_lost_gap_line_counts_the_line_after_it_lost_without_offering_it() {
    let core = core_id(42);
    // The send is lost, then the gap before the clock read.
    let Recorded {
        recorder,
        bytes,
        offered,
    } = recorder(core, opened(vec![Appended::Lost, Appended::Lost]), 0);
    let item = recorder.send(Route::CoreInbox, 1_u8);
    recorder.clock(7);
    recorder.take(item);
    assert!(
        !offered
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.contains("\"clock\"")),
        "a line after a lost gap is not offered"
    );
    let log = load(core, &bytes).unwrap();
    assert_eq!(
        kinds(&log),
        [(1, "process"), (2, "thread"), (6, "gap"), (7, "take")]
    );
    assert_eq!(
        log.lines[2].line.kind,
        Kind::Gap(Gap {
            lost: NonZeroU64::new(3).unwrap()
        })
    );
}

#[test]
fn a_gap_written_by_a_new_thread_comes_before_its_thread_line() {
    let core = core_id(43);
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, opened(vec![Appended::Lost]), 0);
    recorder.clock(1);
    let worker = recorder.clone();
    std::thread::spawn(move || {
        assert_eq!(
            worker.thread("worker", "worker", Apartment::Mta),
            Registered::Now
        );
    })
    .join()
    .unwrap();
    let log = load(core, &bytes).unwrap();
    assert_eq!(
        kinds(&log),
        [(1, "process"), (2, "thread"), (4, "gap"), (5, "thread")]
    );
    let worker = Origin::Thread(ThreadNo(NonZeroU32::new(2).unwrap()));
    assert_eq!([log.lines[2].line.th, log.lines[3].line.th], [worker; 2]);
}

#[test]
fn a_sink_that_fails_stops_recording_with_a_stopped_line() {
    let core = core_id(13);
    let Recorded {
        recorder, bytes, ..
    } = recorder(
        core,
        opened(vec![Appended::Failed("disk full".to_owned())]),
        0,
    );
    let item = recorder.send(Route::CoreInbox, 1_u8);
    assert_eq!(item.stamp(), Stamp::Off);
    assert_eq!(
        recorder.stopped(),
        Some(StopWhy::Failed("disk full".to_owned()))
    );
    recorder.clock(1);
    recorder.quit();
    let log = load(core, &bytes).unwrap();
    assert_eq!(kinds(&log), [(1, "process"), (2, "thread"), (3, "stopped")]);
    assert_eq!(
        log.lines[2].line.kind,
        Kind::Stopped(Stopped {
            why: StopWhy::Failed("disk full".to_owned())
        })
    );
}

#[test]
fn a_failure_while_numbering_a_thread_is_stopped_under_its_number() {
    let core = core_id(44);
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, opened(vec![Appended::Failed("gone".to_owned())]), 0);
    let worker = recorder.clone();
    std::thread::spawn(move || {
        assert_eq!(
            worker.thread("worker", "worker", Apartment::Mta),
            Registered::NotRecording
        );
    })
    .join()
    .unwrap();
    let log = load(core, &bytes).unwrap();
    assert_eq!(kinds(&log), [(1, "process"), (2, "thread"), (3, "stopped")]);
    let worker = Origin::Thread(ThreadNo(NonZeroU32::new(2).unwrap()));
    assert_eq!(log.lines[2].line.th, worker);
}

#[test]
fn an_item_that_cannot_be_written_stops_recording_with_a_stopped_line() {
    let core = core_id(45);
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, Vec::new(), 0);
    let mut keyed = BTreeMap::new();
    keyed.insert((1_u8, 2_u8), 3_u8);
    let item = recorder.send(Route::CoreInbox, keyed);
    assert_eq!(item.stamp(), Stamp::Off);
    assert!(matches!(recorder.stopped(), Some(StopWhy::Failed(_))));
    let log = load(core, &bytes).unwrap();
    assert_eq!(kinds(&log), [(1, "process"), (2, "thread"), (3, "stopped")]);
}

/// An item the keyboard hook posted or the audio thread gave writes no line
/// of its own, so its take writes it whole, with the key's number and its
/// place, or the pass's number; the item is given back as it was.
#[test]
fn a_take_of_a_hooks_or_a_passs_item_writes_the_item() {
    let core = core_id(46);
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, Vec::new(), 0);
    let key = Stamped::made(Stamp::Key { seq: 9, place: 2 }, "down".to_owned());
    assert_eq!(key.stamp(), Stamp::Key { seq: 9, place: 2 });
    assert_eq!(key.item(), "down");
    assert_eq!(recorder.take(key), "down");
    let pass = Stamped::made(Stamp::Pass(4), 17_u32);
    assert_eq!(pass.stamp(), Stamp::Pass(4));
    assert_eq!(recorder.take(pass), 17);
    let log = load(core, &bytes).unwrap();
    let takes: Vec<&Kind> = log
        .lines
        .iter()
        .map(|line| &line.line.kind)
        .skip(2)
        .collect();
    assert_eq!(
        takes,
        [
            &Kind::Take(Take::Key {
                seq: 9,
                place: 2,
                item: json(&serde_json::json!("down")),
            }),
            &Kind::Take(Take::Pass {
                n: 4,
                item: json(&serde_json::json!(17)),
            }),
        ]
    );
}

/// A taken item, or a pipe's message, that cannot be written as JSON stops
/// recording with a `stopped` line; the item is still given to its
/// reducer, and a message read is stamped off.
#[test]
fn an_item_taken_or_received_that_cannot_be_written_stops_recording() {
    let unwritable = || BTreeMap::from([((1_u8, 2_u8), 3_u8)]);
    let core = core_id(47);
    let Recorded {
        recorder: taking,
        bytes,
        ..
    } = recorder(core, Vec::new(), 0);
    let taken = taking.take(Stamped::made(Stamp::Key { seq: 1, place: 1 }, unwritable()));
    assert_eq!(taken, unwritable());
    assert_eq!(
        taking.stopped(),
        Some(StopWhy::Failed(
            "a taken item cannot be written as JSON: key must be a string".to_owned()
        ))
    );
    let log = load(core, &bytes).unwrap();
    assert_eq!(kinds(&log), [(1, "process"), (2, "thread"), (3, "stopped")]);
    let outpost = outpost_id(48);
    let Recorded {
        recorder, bytes, ..
    } = recorder(core_id(49), Vec::new(), 0);
    let message = recorder.receive(pipe(outpost, Dir::ToCore, 1), unwritable());
    assert_eq!(message.stamp(), Stamp::Off);
    assert_eq!(
        recorder.stopped(),
        Some(StopWhy::Failed(
            "a pipe message cannot be written as JSON: key must be a string".to_owned()
        ))
    );
    let log = load(core_id(49), &bytes).unwrap();
    assert_eq!(kinds(&log), [(1, "process"), (2, "thread"), (3, "stopped")]);
    // A recorder that is off reads a message with no line, stamped off.
    let off = Recorder::off().receive(pipe(outpost, Dir::ToCore, 2), 5_u8);
    assert_eq!(off.parts(), (Stamp::Off, 5));
}

#[test]
fn a_panic_on_the_thread_holding_the_lock_writes_nothing_and_waits_for_nothing() {
    let core = core_id(46);
    let slot: Arc<Mutex<Option<Recorder>>> = Arc::new(Mutex::new(None));
    let inner = Arc::clone(&slot);
    // The clock's line is offered with the lock held, and the sink then
    // reports a panic, as a panic inside an append would: a wait for the
    // lock there would never end.
    let mut script = opened(Vec::new());
    script.push(Step::Then(Box::new(move || {
        let recorder = inner.lock().unwrap().clone().unwrap();
        recorder.panic(
            ("inside", "sink.rs:1:1"),
            PanicCatch::Uncaught,
            || Backtrace::NotCaptured,
            Waits::ForTheLock,
        );
    })));
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, script, 0);
    *slot.lock().unwrap() = Some(recorder.clone());
    recorder.clock(1);
    let log = load(core, &bytes).unwrap();
    assert_eq!(kinds(&log), [(1, "process"), (2, "thread"), (3, "clock")]);
}

#[test]
fn a_panic_on_another_thread_while_the_lock_is_held_waits_unless_it_never_waits() {
    let core = core_id(45);
    let slot: Arc<Mutex<Option<Recorder>>> = Arc::new(Mutex::new(None));
    let inner = Arc::clone(&slot);
    let waiting: Arc<Mutex<Option<std::thread::JoinHandle<()>>>> = Arc::new(Mutex::new(None));
    let started = Arc::clone(&waiting);
    // With the lock held for the clock's line, a thread that never waits
    // writes nothing and ends before the lock is let go; one that waits is
    // started, and writes its line once the lock is let go.
    let mut script = opened(Vec::new());
    script.push(Step::Then(Box::new(move || {
        let recorder = inner.lock().unwrap().clone().unwrap();
        let never = recorder.clone();
        std::thread::spawn(move || {
            never.panic(
                ("never", "a.rs:1:1"),
                PanicCatch::Uncaught,
                || Backtrace::NotCaptured,
                Waits::Never,
            );
        })
        .join()
        .unwrap();
        *started.lock().unwrap() = Some(std::thread::spawn(move || {
            recorder.panic(
                ("waits", "a.rs:2:2"),
                PanicCatch::Uncaught,
                || Backtrace::NotCaptured,
                Waits::ForTheLock,
            );
        }));
    })));
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, script, 0);
    *slot.lock().unwrap() = Some(recorder.clone());
    recorder.clock(1);
    waiting.lock().unwrap().take().unwrap().join().unwrap();
    let log = load(core, &bytes).unwrap();
    let kinds = kinds(&log);
    let kinds: Vec<_> = kinds.iter().map(|(_, kind)| *kind).collect();
    assert_eq!(kinds, ["process", "thread", "clock", "thread", "panic"]);
}

#[test]
fn a_panic_after_a_panic_inside_an_append_is_written_through_the_poisoned_lock() {
    let core = core_id(47);
    let mut script = opened(Vec::new());
    script.push(Step::Then(Box::new(|| panic!("the sink panicked"))));
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, script, 0);
    let panicked = std::panic::catch_unwind(AssertUnwindSafe(|| recorder.clock(1)));
    assert!(panicked.is_err());
    recorder.panic(
        ("after", "a.rs:2:2"),
        PanicCatch::Uncaught,
        || Backtrace::NotCaptured,
        Waits::ForTheLock,
    );
    let log = load(core, &bytes).unwrap();
    assert_eq!(kinds(&log), [(1, "process"), (2, "thread"), (3, "panic")]);
}

#[test]
fn a_line_written_while_a_thread_ends_is_counted_lost() {
    /// Records a clock read as its thread's values are destroyed.
    struct AtExit(Recorder);
    impl Drop for AtExit {
        fn drop(&mut self) {
            self.0.clock(99);
        }
    }
    thread_local! {
        static AT_EXIT: RefCell<Option<AtExit>> = const { RefCell::new(None) };
    }
    let core = core_id(48);
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, Vec::new(), 0);
    let worker = recorder.clone();
    std::thread::spawn(move || {
        // Set first, so that it is destroyed after the recorder's numbers,
        // which are destroyed in the reverse of the order they were made.
        AT_EXIT.with_borrow_mut(|slot| *slot = Some(AtExit(worker.clone())));
        assert_eq!(
            worker.thread("worker", "worker", Apartment::Mta),
            Registered::Now
        );
    })
    .join()
    .unwrap();
    recorder.clock(1);
    let log = load(core, &bytes).unwrap();
    assert_eq!(
        kinds(&log),
        [
            (1, "process"),
            (2, "thread"),
            (3, "thread"),
            (5, "gap"),
            (6, "clock")
        ]
    );
}

#[test]
fn a_thread_that_records_unnamed_gets_its_line_first() {
    let core = core_id(14);
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, Vec::new(), 0);
    let object = recorder.mint();
    recorder.call(
        "Get",
        Vec::new,
        || (),
        |()| match object {
            ObjectRef::Id { object, .. } => Raw::Object(object),
            ObjectRef::Off => Raw::Null,
        },
    );
    let releaser = recorder.clone();
    std::thread::Builder::new()
        .name("uia-callback".to_owned())
        .spawn(move || releaser.release(object))
        .unwrap()
        .join()
        .unwrap();
    let log = load(core, &bytes).unwrap();
    assert_eq!(
        kinds(&log),
        [
            (1, "process"),
            (2, "thread"),
            (3, "call"),
            (4, "answer"),
            (5, "thread"),
            (6, "release")
        ]
    );
    let Kind::Thread(start) = &log.lines[4].line.kind else {
        panic!("{:?}", log.lines[4]);
    };
    assert_eq!(start.role, ThreadRole::Unnamed);
    assert_eq!(start.name.as_deref(), Some("uia-callback"));
}

/// A start whose first lines cannot be written abandons its sink, whose
/// drop then deletes what it holds, so that no log is left with a header
/// and no process line; a start that writes them does not.
#[test]
fn a_start_that_fails_after_writing_abandons_its_sink() {
    for (script, abandons) in [
        (vec![Step::Answer(Appended::Lost)], true),
        (
            vec![
                Step::Answer(WRITTEN),
                Step::Answer(Appended::Failed("disk full".to_owned())),
            ],
            true,
        ),
        (Vec::new(), false),
    ] {
        let abandoned = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let sink = Buffer {
            bytes: Arc::default(),
            offered: Arc::default(),
            script: script.into(),
            abandoned: Arc::clone(&abandoned),
        };
        let started = Recorder::start(
            Box::new(sink),
            Box::new(MemoryStore::default()),
            core_id(13),
            &header(),
            process_start(),
            main_thread(),
            Box::new(|| 0),
        );
        assert_eq!(started.is_err(), abandons);
        assert_eq!(abandoned.load(Ordering::Relaxed), abandons);
    }
}

/// A reducer's clock read is written as a `clock` line;
/// a call writes its arguments before it and its answer after.
#[test]
fn a_clock_read_and_a_call_are_written() {
    let memory = crate::memory::Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    memory.recorder.clock(42);
    let dead = memory.recorder.call(
        "gate",
        Vec::new,
        || true,
        |dead| crate::raw::Raw::Bool(*dead),
    );
    assert!(dead);
    let written = memory.written().unwrap();
    assert_eq!(written[0], ("clock", r#"{"us":42}"#.to_owned()));
    assert_eq!(
        written[1..]
            .iter()
            .map(|(kind, _)| *kind)
            .collect::<Vec<_>>(),
        ["call", "answer"]
    );
    assert!(
        written[2].1.contains(r#""result":{"bool":true}"#),
        "{written:?}"
    );
}

/// Lines lost before they reached the recorder are counted in a `gap` before
/// the next line;
/// an observation that cannot be written as JSON stops recording, and
/// nothing is written after.
#[test]
fn a_counted_loss_and_an_unwritable_observation_are_written() {
    let memory = crate::memory::Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    memory.recorder.input();
    memory
        .recorder
        .lost(NonZeroU64::new(3).unwrap(), "a test's ring");
    memory.recorder.clock(7);
    let unwritable = serde_json::from_str::<u8>("not json").unwrap_err();
    Carrier::of(memory.recorder).observe(|| Err(unwritable));
    memory.recorder.clock(8);
    let written = memory.written().unwrap();
    let kinds: Vec<&str> = written.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(kinds, ["take", "gap", "clock", "stopped"], "{written:?}");
    assert_eq!(written[1].1, r#"{"lost":3}"#);
    assert!(
        written[3]
            .1
            .contains("an observation cannot be written as JSON"),
        "{written:?}"
    );
    assert!(matches!(
        memory.recorder.stopped(),
        Some(StopWhy::Failed(_))
    ));
}

/// In a log whose sink holds every line, as a recording's segments do,
/// records a ring dropped end the log as `Failed`, naming the ring, where a
/// ring's log counts them in a `gap` and goes on.
#[test]
fn a_loss_ends_a_log_that_holds_every_line_naming_its_ring() {
    let memory = crate::memory::Memory::holding_every_line(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    memory.recorder.input();
    memory
        .recorder
        .lost(NonZeroU64::new(3).unwrap(), "a test's ring");
    memory.recorder.clock(7);
    let written = memory.written().unwrap();
    let kinds: Vec<&str> = written.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(kinds, ["take", "stopped"], "{written:?}");
    assert!(
        written[1]
            .1
            .contains("a test's ring dropped 3 record(s), its ring full"),
        "{written:?}"
    );
}
