//! The recorder's logs read back by the loader, finalized and sealed.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::num::{NonZeroU32, NonZeroU64};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::blob::Hash;
use crate::finalize::{Finalized, finalize};
use crate::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole, ThreadNo};
use crate::line::{
    Answer, Apartment, Backtrace, Call, Clock, Cut, End, Exit, Gap, Header, Json, Kind, Line,
    Origin, ProcessStart, Profile, Receive, Release, Sent, StopWhy, Stopped, Take, ThreadRole,
    ThreadStart, VERSION, VideoStart, Windows, header_text,
};
use crate::load::{Ending, Folder, LoadError, Log, Untyped, load_folder, load_log, load_sealed};
use crate::memory::MemoryStore;
use crate::raw::Raw;
use crate::recorder::{Appended, ObjectRef, Recorder, Registered, Sink, Stamp};
use crate::seal::{SealError, SealFolderError, seal, seal_folder};
use crate::utf16::Utf16;

/// What a [`Buffer`] does with the line it is offered: written, lost or
/// failed by its script, in turn, and written once the script is done;
/// or a call back into the test before it writes.
enum Step {
    /// As the sink answers.
    Answer(Appended),
    /// Runs the test's closure, then writes the line.
    Then(Box<dyn FnOnce() + Send>),
}

/// A sink into a shared buffer, following its script, which also records
/// every line it was offered.
struct Buffer {
    bytes: Arc<Mutex<Vec<u8>>>,
    offered: Arc<Mutex<Vec<String>>>,
    script: VecDeque<Step>,
    abandoned: Arc<std::sync::atomic::AtomicBool>,
}

impl Sink for Buffer {
    fn append(&mut self, line: &[u8]) -> Appended {
        self.offered
            .lock()
            .unwrap()
            .push(String::from_utf8(line.to_vec()).unwrap());
        let outcome = match self.script.pop_front() {
            Some(Step::Answer(outcome)) => outcome,
            Some(Step::Then(then)) => {
                then();
                Appended::Written
            }
            None => Appended::Written,
        };
        if outcome == Appended::Written {
            self.bytes.lock().unwrap().extend_from_slice(line);
        }
        outcome
    }

    fn append_last(&mut self, lines: &[u8]) -> Appended {
        self.bytes.lock().unwrap().extend_from_slice(lines);
        Appended::Written
    }

    fn abandon(&mut self) {
        self.abandoned.store(true, Ordering::Relaxed);
    }
}

fn header() -> Header {
    Header {
        version: VERSION,
        commit: "abc".to_owned(),
        profile: Profile::Debug,
        windows: Windows {
            build: 26300,
            revision: 1,
            display_version: Utf16::from("25H2"),
            uia_core: Utf16::from("10.0.26300.1"),
        },
        frequency: NonZeroU64::new(10_000_000).unwrap(),
        offset: 1_000,
        video: VideoStart::None,
    }
}

fn core_id(pid: u32) -> LogId {
    LogId::Core {
        pid: NonZeroU32::new(pid).unwrap(),
        generation: NonZeroU32::MIN,
    }
}

fn outpost_id(pid: u32) -> LogId {
    LogId::Reader {
        role: ReaderRole::Outpost,
        pid: NonZeroU32::new(pid).unwrap(),
        generation: NonZeroU32::MIN,
        peer: std::num::NonZeroU64::MIN,
    }
}

fn main_thread() -> ThreadStart {
    ThreadStart {
        name: Some("main".to_owned()),
        role: ThreadRole::Named("main".to_owned()),
        apartment: Apartment::None,
    }
}

fn process_start<C>() -> ProcessStart<C> {
    ProcessStart {
        pid: NonZeroU32::MIN,
        image: Utf16::from("core.exe"),
        created: 1,
        start: crate::start::Start::Unreplayed,
    }
}

/// A recorder's log and what its sink was offered.
struct Recorded {
    recorder: Recorder,
    bytes: Arc<Mutex<Vec<u8>>>,
    offered: Arc<Mutex<Vec<String>>>,
}

/// A recorder for `log` over a buffer with `script`, its clock counting
/// one microsecond a read from `from`.
fn recorder(log: LogId, script: Vec<Step>, from: u64) -> Recorded {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let offered = Arc::new(Mutex::new(Vec::new()));
    let sink = Buffer {
        bytes: Arc::clone(&bytes),
        offered: Arc::clone(&offered),
        script: script.into(),
        abandoned: Arc::default(),
    };
    let clock = Arc::new(AtomicU64::new(from));
    let (recorder, _) = Recorder::start(
        Box::new(sink),
        Box::new(MemoryStore::default()),
        log,
        &header(),
        process_start(),
        main_thread(),
        Box::new(move || clock.fetch_add(1, Ordering::Relaxed)),
    )
    .unwrap();
    Recorded {
        recorder,
        bytes,
        offered,
    }
}

/// The header, the process line and the main thread's line written, then
/// `rest`.
fn opened(rest: Vec<Appended>) -> Vec<Step> {
    [Appended::Written, Appended::Written, Appended::Written]
        .into_iter()
        .chain(rest)
        .map(Step::Answer)
        .collect()
}

fn load(log: LogId, bytes: &Arc<Mutex<Vec<u8>>>) -> Result<Log, LoadError> {
    let bytes = bytes.lock().unwrap().clone();
    load_log(log, &[(NonZeroU32::MIN, &bytes)], &empty(), &Untyped)
}

/// A blob store that holds nothing, for a log that names no blob.
fn empty() -> BTreeMap<Hash, Vec<u8>> {
    BTreeMap::new()
}

fn kinds(log: &Log) -> Vec<(u64, &'static str)> {
    log.lines
        .iter()
        .map(|line| (line.n.get(), line.line.kind.name()))
        .collect()
}

fn pipe(child: LogId, dir: Dir, place: u32) -> PipePlace {
    PipePlace {
        pipe: PipeId { child, dir },
        place: NonZeroU32::new(place).unwrap(),
    }
}

fn json(item: &serde_json::Value) -> Json {
    Json::of(item).unwrap()
}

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
                    ObjectRef::Id(object) => Raw::Object(object),
                    ObjectRef::Off => Raw::Null,
                },
            );
            assert_eq!(answer, 7);
            recorder.send("done".to_owned())
        })
    };
    let done = worker.join().unwrap();
    assert!(matches!(done.stamp(), Stamp::Line(_)));
    assert_eq!(recorder.take(done), "done");
    recorder.pipe_send(pipe(outpost, Dir::ToChild, 1));
    let message = recorder.receive(pipe(outpost, Dir::ToCore, 1), 42_u32);
    recorder.clock(5);
    assert_eq!(recorder.take(message), 42);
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
            (12, "stopped"),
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
    assert_eq!(line(6).kind, Kind::Send(Sent::Hand(json(&"done".into()))));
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
    let item = recorder.send(1_u8);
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
    let item = recorder.send(1_u8);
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
    let item = recorder.send(1_u8);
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
    let item = recorder.send(1_u8);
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
    let item = recorder.send(keyed);
    assert_eq!(item.stamp(), Stamp::Off);
    assert!(matches!(recorder.stopped(), Some(StopWhy::Failed(_))));
    let log = load(core, &bytes).unwrap();
    assert_eq!(kinds(&log), [(1, "process"), (2, "thread"), (3, "stopped")]);
}

#[test]
fn a_panic_while_the_lock_is_held_writes_nothing_and_waits_for_nothing() {
    let core = core_id(46);
    let slot: Arc<Mutex<Option<Recorder>>> = Arc::new(Mutex::new(None));
    let inner = Arc::clone(&slot);
    // The clock's line is offered with the lock held, and the sink then
    // reports a panic, as a panic inside an append would.
    let mut script = opened(Vec::new());
    script.push(Step::Then(Box::new(move || {
        let recorder = inner.lock().unwrap().clone().unwrap();
        recorder.panic("inside", "sink.rs:1:1", Backtrace::NotCaptured);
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
fn a_panic_after_a_panic_inside_an_append_is_written_through_the_poisoned_lock() {
    let core = core_id(47);
    let mut script = opened(Vec::new());
    script.push(Step::Then(Box::new(|| panic!("the sink panicked"))));
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, script, 0);
    let panicked = std::panic::catch_unwind(AssertUnwindSafe(|| recorder.clock(1)));
    assert!(panicked.is_err());
    recorder.panic("after", "a.rs:2:2", Backtrace::NotCaptured);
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
            ObjectRef::Id(object) => Raw::Object(object),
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

/// `lines`, written as one log after `header`.
fn log_text_with(header: &Header, lines: &[Line]) -> String {
    let mut text = header_text(header).unwrap();
    for line in lines {
        text.push_str(&line.text().unwrap());
    }
    text
}

/// `lines`, written as one log after the header.
fn log_text(lines: &[Line]) -> String {
    log_text_with(&header(), lines)
}

fn line(p: LogId, th: u32, t: u64, kind: Kind) -> Line {
    Line {
        p,
        th: Origin::Thread(ThreadNo(NonZeroU32::new(th).unwrap())),
        t,
        kind,
    }
}

fn finalizer(p: LogId, kind: Kind) -> Line {
    Line {
        p,
        th: Origin::Finalizer,
        t: 9,
        kind,
    }
}

fn opening(p: LogId) -> Vec<Line> {
    vec![
        line(p, 1, 0, Kind::Process(process_start())),
        line(p, 1, 0, Kind::Thread(main_thread())),
    ]
}

fn thread_line(p: LogId, th: u32) -> Line {
    line(p, th, 1, Kind::Thread(main_thread()))
}

fn clock_line(p: LogId, th: u32) -> Line {
    line(p, th, 1, Kind::Clock(Clock { us: 1 }))
}

/// Loads `lines` as `log`'s one segment, and returns the rule it broke.
fn refused(log: LogId, lines: &[Line]) -> String {
    match load_log(
        log,
        &[(NonZeroU32::MIN, log_text(lines).as_bytes())],
        &empty(),
        &Untyped,
    ) {
        Err(LoadError::Rule { why, .. }) => why,
        other => panic!("not refused by a rule: {other:?}"),
    }
}

/// `opening(log)` followed by `rest`.
fn opened_with(log: LogId, rest: Vec<Line>) -> Vec<Line> {
    let mut lines = opening(log);
    lines.extend(rest);
    lines
}

#[test]
fn a_take_of_a_stamp_no_line_holds_is_refused() {
    let core = core_id(12);
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, Vec::new(), 0);
    recorder.take(recorder.send(1_u8));
    // Broken on purpose: the send line is removed, so the take names
    // nothing.
    let text = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
    let broken: String = text
        .lines()
        .filter(|line| !line.contains("\"send\""))
        .flat_map(|line| [line, "\n"])
        .collect();
    let error = load_log(
        core,
        &[(NonZeroU32::MIN, broken.as_bytes())],
        &empty(),
        &Untyped,
    )
    .unwrap_err();
    assert!(
        matches!(&error, LoadError::Rule { why, .. } if why.contains("no send or receive line")),
        "{error}"
    );
    // The unbroken log loads.
    load(core, &bytes).unwrap();
}

#[test]
fn an_answer_to_no_call_and_an_object_never_given_are_refused() {
    let core = core_id(15);
    let answered = opened_with(
        core,
        vec![line(
            core,
            1,
            1,
            Kind::Answer(Answer {
                call: NonZeroU64::new(2).unwrap(),
                result: Raw::Null,
            }),
        )],
    );
    assert!(refused(core, &answered).contains("no call"));

    let called = opened_with(
        core,
        vec![line(
            core,
            1,
            1,
            Kind::Call(Call {
                kind: "Get".to_owned(),
                args: vec![Raw::Object("o1.1".parse().unwrap())],
            }),
        )],
    );
    assert!(refused(core, &called).contains("no answer or callback gave"));

    let released = opened_with(
        core,
        vec![line(
            core,
            1,
            1,
            Kind::Release(Release {
                object: "o1.1".parse().unwrap(),
            }),
        )],
    );
    assert!(refused(core, &released).contains("a release of o1.1"));
}

#[test]
fn the_loader_refuses_threads_out_of_their_order() {
    let core = core_id(50);
    let skipped = opened_with(core, vec![thread_line(core, 3)]);
    assert!(refused(core, &skipped).contains("thread 3 is numbered where thread 2 is next"));

    let twice = opened_with(core, vec![thread_line(core, 2), thread_line(core, 2)]);
    assert!(refused(core, &twice).contains("numbered twice"));

    let unnumbered = opened_with(core, vec![clock_line(core, 2)]);
    assert!(refused(core, &unnumbered).contains("before its thread line"));

    // A stopped line may come from the thread numbered next, whose own
    // line the failure kept from being written, and from no other.
    let stop = |th| line(core, th, 2, Kind::Stopped(Stopped { why: StopWhy::Quit }));
    let next = opened_with(core, vec![thread_line(core, 2), stop(3)]);
    load_log(
        core,
        &[(NonZeroU32::MIN, log_text(&next).as_bytes())],
        &empty(),
        &Untyped,
    )
    .unwrap();
    let beyond = opened_with(core, vec![thread_line(core, 2), stop(4)]);
    assert!(refused(core, &beyond).contains("thread 4 writes a stopped line"));
}

#[test]
fn the_loader_refuses_lines_out_of_their_place() {
    let core = core_id(51);
    let other = outpost_id(52);
    let mut foreign = opening(core);
    foreign.push(clock_line(other, 1));
    assert!(refused(core, &foreign).contains("a line of outpost-52-1"));

    let second = opened_with(core, vec![line(core, 1, 1, Kind::Process(process_start()))]);
    assert!(refused(core, &second).contains("a second process line"));

    let headless = vec![thread_line(core, 1)];
    assert!(refused(core, &headless).contains("does not begin with its process line"));

    let not_first = vec![line(core, 2, 0, Kind::Process(process_start()))];
    assert!(refused(core, &not_first).contains("not its first thread's"));

    let after_end = opened_with(
        core,
        vec![
            finalizer(
                core,
                Kind::End(End {
                    exit: Exit::Code(0),
                }),
            ),
            clock_line(core, 1),
        ],
    );
    assert!(refused(core, &after_end).contains("after the log's end"));

    let after_stop = opened_with(
        core,
        vec![
            line(core, 1, 1, Kind::Stopped(Stopped { why: StopWhy::Quit })),
            clock_line(core, 1),
        ],
    );
    assert!(refused(core, &after_stop).contains("after recording stopped"));

    let finalizer_clock = opened_with(core, vec![finalizer(core, Kind::Clock(Clock { us: 1 }))]);
    assert!(refused(core, &finalizer_clock).contains("the finalizing wrote a clock line"));

    let thread_cut = opened_with(
        core,
        vec![line(core, 1, 1, Kind::Cut(Cut::Torn(NonZeroU64::MIN)))],
    );
    assert!(refused(core, &thread_cut).contains("a thread wrote a cut line"));

    let overflow = opened_with(
        core,
        vec![line(
            core,
            1,
            1,
            Kind::Gap(Gap {
                lost: NonZeroU64::MAX,
            }),
        )],
    );
    assert!(refused(core, &overflow).contains("past the last number"));
}

#[test]
fn the_loader_refuses_segments_out_of_their_order_and_other_versions() {
    let core = core_id(53);
    let text = log_text(&opening(core));
    let third = NonZeroU32::new(3).unwrap();
    assert!(matches!(
        load_log(
            core,
            &[(NonZeroU32::MIN, text.as_bytes()), (third, b"")],
            &empty(),
            &Untyped,
        ),
        Err(LoadError::Segments(_))
    ));

    let later = Header {
        version: VERSION + 1,
        ..header()
    };
    let text = log_text_with(&later, &opening(core));
    assert!(matches!(
        load_log(core, &[(NonZeroU32::MIN, text.as_bytes())], &empty(), &Untyped),
        Err(LoadError::Header { why }) if why.contains("its version is 5")
    ));
}

#[test]
fn a_torn_last_line_is_the_cut_and_a_torn_line_elsewhere_is_refused() {
    let core = core_id(16);
    let whole = log_text(&opening(core));
    let mut last = whole.clone().into_bytes();
    last.extend_from_slice(b"{\"p\":\"core-16-1\",\"th\":1");
    last.extend_from_slice(&[0; 64]);
    let log = load_log(core, &[(NonZeroU32::MIN, &last)], &empty(), &Untyped).unwrap();
    assert_eq!(
        log.ending,
        Ending::Unfinalized {
            torn: NonZeroU64::new(23)
        }
    );
    assert_eq!(log.lines.len(), 2);

    // A next segment prepared ahead and never written does not make the
    // torn line an inner one.
    let second = NonZeroU32::new(2).unwrap();
    let third = NonZeroU32::new(3).unwrap();
    let log = load_log(
        core,
        &[(NonZeroU32::MIN, &last), (second, &[0; 32]), (third, b"")],
        &empty(),
        &Untyped,
    )
    .unwrap();
    assert_eq!(
        log.ending,
        Ending::Unfinalized {
            torn: NonZeroU64::new(23)
        }
    );

    // A torn line before a segment that holds lines is refused.
    let next = clock_line(core, 1).text().unwrap();
    let error = load_log(
        core,
        &[(NonZeroU32::MIN, &last), (second, next.as_bytes())],
        &empty(),
        &Untyped,
    )
    .unwrap_err();
    assert!(
        matches!(error, LoadError::Torn { segment, .. } if segment == NonZeroU32::MIN),
        "{error}"
    );

    // An empty segment before one that holds lines is refused.
    let error = load_log(
        core,
        &[
            (NonZeroU32::MIN, whole.as_bytes()),
            (second, &[0; 8]),
            (third, next.as_bytes()),
        ],
        &empty(),
        &Untyped,
    )
    .unwrap_err();
    assert!(
        matches!(error, LoadError::Hole { segment, .. } if segment == second),
        "{error}"
    );

    let mut stray = whole.into_bytes();
    stray.extend_from_slice(&[0, 0, b'x']);
    let error = load_log(core, &[(NonZeroU32::MIN, &stray)], &empty(), &Untyped).unwrap_err();
    assert!(matches!(error, LoadError::Torn { .. }), "{error}");
}

#[test]
fn finalizing_cuts_a_torn_line_deletes_unwritten_segments_and_runs_twice() {
    let folder = verbatim_test_temp::TempFolder::new("recording-finalize");
    let core = core_id(17);
    let mut first = log_text(&opening(core)).into_bytes();
    first.extend_from_slice(&[0; 16]);
    let mut second = clock_line(core, 1).text().unwrap().into_bytes();
    second.extend_from_slice(b"{\"p\":\"core-1");
    second.extend_from_slice(&[0; 32]);
    std::fs::write(folder.path().join("core-17-1-1.jsonl"), &first).unwrap();
    std::fs::write(folder.path().join("core-17-1-2.jsonl"), &second).unwrap();
    std::fs::write(folder.path().join("core-17-1-3.jsonl"), [0; 64]).unwrap();

    let unfinalized = load_folder(folder.path(), &Untyped).unwrap();
    assert_eq!(
        unfinalized.logs[0].ending,
        Ending::Unfinalized {
            torn: NonZeroU64::new(12)
        }
    );

    assert_eq!(
        finalize(folder.path(), core, Exit::Code(0xC000_0005), 9, &Untyped).unwrap(),
        Finalized::Cut(NonZeroU64::new(12).unwrap())
    );
    assert!(!folder.path().join("core-17-1-3.jsonl").exists());
    let finalized = load_folder(folder.path(), &Untyped).unwrap();
    let log = &finalized.logs[0];
    assert_eq!(
        log.ending,
        Ending::Finalized {
            exit: Exit::Code(0xC000_0005)
        }
    );
    assert_eq!(
        kinds(log),
        [
            (1, "process"),
            (2, "thread"),
            (3, "clock"),
            (4, "cut"),
            (5, "end")
        ]
    );
    assert_eq!(log.lines[4].line.th, Origin::Finalizer);

    // Run again, as after a recording process that ended mid-way: the log
    // is left as it is, and an unwritten segment left behind is deleted.
    std::fs::write(folder.path().join("core-17-1-3.jsonl"), [0; 64]).unwrap();
    assert_eq!(
        finalize(folder.path(), core, Exit::Unknown, 10, &Untyped).unwrap(),
        Finalized::Before
    );
    assert!(!folder.path().join("core-17-1-3.jsonl").exists());
    assert_eq!(load_folder(folder.path(), &Untyped).unwrap(), finalized);
}

#[test]
fn finalizing_writes_an_unknown_exit() {
    let folder = verbatim_test_temp::TempFolder::new("recording-unknown");
    let core = core_id(18);
    std::fs::write(
        folder.path().join("core-18-1-1.jsonl"),
        log_text(&opening(core)),
    )
    .unwrap();
    assert_eq!(
        finalize(folder.path(), core, Exit::Unknown, 9, &Untyped).unwrap(),
        Finalized::Whole
    );
    let log = &load_folder(folder.path(), &Untyped).unwrap().logs[0];
    assert_eq!(
        log.ending,
        Ending::Finalized {
            exit: Exit::Unknown
        }
    );
    assert!(
        std::fs::read_to_string(folder.path().join("core-18-1-1.jsonl"))
            .unwrap()
            .ends_with("\"end\":{\"exit\":\"unknown\"}}\n")
    );
}

#[test]
fn a_folder_entry_that_is_no_part_of_a_recording_is_refused() {
    let folder = verbatim_test_temp::TempFolder::new("recording-stray");
    std::fs::write(folder.path().join("speech-core-1-1.wav"), b"").unwrap();
    std::fs::write(folder.path().join("video.jsonl"), b"").unwrap();
    assert_eq!(load_folder(folder.path(), &Untyped).unwrap().logs, []);
    for stray in [
        "notes.txt",
        "speech-outpost-1-1.wav",
        "modules",
        "core-1-1-+1.jsonl",
    ] {
        std::fs::write(folder.path().join(stray), b"").unwrap();
        assert!(
            matches!(
                load_folder(folder.path(), &Untyped),
                Err(LoadError::Stray(_))
            ),
            "{stray}"
        );
        std::fs::remove_file(folder.path().join(stray)).unwrap();
    }
}

/// Core's and an outpost's logs, where the outpost receives Core's message
/// at an earlier time than Core sent it, and answers.
fn exchange_lines(core_send_t: u64, outpost_receive_t: u64) -> (Vec<Line>, Vec<Line>) {
    let core = core_id(30);
    let outpost = outpost_id(31);
    let mut core_lines = opening(core);
    core_lines.extend([
        line(
            core,
            1,
            core_send_t,
            Kind::Send(Sent::Pipe(pipe(outpost, Dir::ToChild, 1))),
        ),
        line(
            core,
            1,
            200,
            Kind::Receive(Receive {
                at: pipe(outpost, Dir::ToCore, 1),
                item: json(&"pong".into()),
            }),
        ),
    ]);
    let mut outpost_lines = opening(outpost);
    outpost_lines.extend([
        line(
            outpost,
            1,
            outpost_receive_t,
            Kind::Receive(Receive {
                at: pipe(outpost, Dir::ToChild, 1),
                item: json(&"ping".into()),
            }),
        ),
        line(
            outpost,
            1,
            150,
            Kind::Send(Sent::Pipe(pipe(outpost, Dir::ToCore, 1))),
        ),
    ]);
    (core_lines, outpost_lines)
}

fn folder_of(logs: &[(LogId, &[Line])]) -> Folder {
    Folder {
        logs: logs
            .iter()
            .map(|(id, lines)| {
                load_log(
                    *id,
                    &[(NonZeroU32::MIN, log_text(lines).as_bytes())],
                    &empty(),
                    &Untyped,
                )
                .unwrap()
            })
            .collect(),
    }
}

fn exchange(core_send_t: u64, outpost_receive_t: u64) -> Folder {
    let (core_lines, outpost_lines) = exchange_lines(core_send_t, outpost_receive_t);
    folder_of(&[(core_id(30), &core_lines), (outpost_id(31), &outpost_lines)])
}

#[test]
fn sealing_orders_by_the_pipes_before_the_clock() {
    let sealed = seal(&exchange(100, 90), VideoStart::None).unwrap();
    let order: Vec<(String, &str)> = sealed
        .text
        .lines()
        .skip(1)
        .map(|text| {
            let line: Line = serde_json::from_str(text).unwrap();
            (line.p.to_string(), line.kind.name())
        })
        .collect();
    let names: Vec<(&str, &str)> = order.iter().map(|(p, kind)| (p.as_str(), *kind)).collect();
    assert_eq!(
        names,
        [
            ("core-30-1", "process"),
            ("core-30-1", "thread"),
            ("outpost-31-1-1", "process"),
            ("outpost-31-1-1", "thread"),
            ("core-30-1", "send"),
            ("outpost-31-1-1", "receive"),
            ("outpost-31-1-1", "send"),
            ("core-30-1", "receive"),
        ]
    );
    assert_eq!(sealed.unfinalized.len(), 2);
    // The sealed file loads back to the same logs.
    let loaded = load_sealed(sealed.text.as_bytes(), &empty(), &Untyped).unwrap();
    let original = exchange(100, 90);
    for (back, log) in loaded.logs.iter().zip(&original.logs) {
        assert_eq!(back.lines, log.lines);
    }
}

#[test]
fn sealing_refuses_a_message_received_but_never_sent() {
    let mut folder = exchange(100, 90);
    // Broken on purpose: Core's send is removed.
    folder.logs[0]
        .lines
        .retain(|line| !matches!(line.line.kind, Kind::Send(_)));
    assert!(
        matches!(
            seal(&folder, VideoStart::None),
            Err(SealError::Unsent { .. })
        ),
        "{:?}",
        seal(&folder, VideoStart::None)
    );
}

#[test]
fn sealing_accepts_a_message_whose_sender_stopped_for_a_failure() {
    let (mut core_lines, outpost_lines) = exchange_lines(100, 90);
    // Core stopped recording before its send, and sent the message on.
    core_lines[2] = line(
        core_id(30),
        1,
        100,
        Kind::Stopped(Stopped {
            why: StopWhy::Failed("disk full".to_owned()),
        }),
    );
    core_lines.truncate(3);
    let folder = folder_of(&[(core_id(30), &core_lines), (outpost_id(31), &outpost_lines)]);
    seal(&folder, VideoStart::None).unwrap();

    // A sender that quit sent nothing after its `stopped` line.
    core_lines[2] = line(
        core_id(30),
        1,
        100,
        Kind::Stopped(Stopped { why: StopWhy::Quit }),
    );
    let folder = folder_of(&[(core_id(30), &core_lines), (outpost_id(31), &outpost_lines)]);
    assert!(matches!(
        seal(&folder, VideoStart::None),
        Err(SealError::Unsent { .. })
    ));
}

#[test]
fn sealing_refuses_pipes_that_do_not_pair_and_orders_that_contradict() {
    let core = core_id(30);
    let outpost = outpost_id(31);
    let (core_lines, outpost_lines) = exchange_lines(100, 90);

    // Two sends at one place.
    let mut twice = core_lines.clone();
    twice.push(line(
        core,
        1,
        300,
        Kind::Send(Sent::Pipe(pipe(outpost, Dir::ToChild, 1))),
    ));
    let folder = folder_of(&[(core, &twice), (outpost, &outpost_lines)]);
    assert!(matches!(
        seal(&folder, VideoStart::None),
        Err(SealError::SentTwice(_))
    ));

    // Two receives at one place.
    let mut twice = outpost_lines.clone();
    twice.push(line(
        outpost,
        1,
        300,
        Kind::Receive(Receive {
            at: pipe(outpost, Dir::ToChild, 1),
            item: json(&"ping".into()),
        }),
    ));
    let folder = folder_of(&[(core, &core_lines), (outpost, &twice)]);
    assert!(matches!(
        seal(&folder, VideoStart::None),
        Err(SealError::ReceivedTwice(_))
    ));

    // A send on the outpost's pipe written by another outpost.
    let stranger = outpost_id(32);
    let mut wrong = opening(stranger);
    wrong.push(line(
        stranger,
        1,
        5,
        Kind::Send(Sent::Pipe(pipe(outpost, Dir::ToCore, 2))),
    ));
    let folder = folder_of(&[
        (core, &core_lines),
        (outpost, &outpost_lines),
        (stranger, &wrong),
    ]);
    assert!(matches!(
        seal(&folder, VideoStart::None),
        Err(SealError::WrongEnd { .. })
    ));

    // Core receives the answer before it sends the question.
    let mut early = opening(core);
    early.push(core_lines[3].clone());
    early.push(core_lines[2].clone());
    let folder = folder_of(&[(core, &early), (outpost, &outpost_lines)]);
    assert!(matches!(
        seal(&folder, VideoStart::None),
        Err(SealError::Cycle)
    ));

    // A log made under another header.
    let mut other = header();
    other.commit = "def".to_owned();
    let text = log_text_with(&other, &outpost_lines);
    let folder = Folder {
        logs: vec![
            folder_of(&[(core, &core_lines)]).logs.remove(0),
            load_log(
                outpost,
                &[(NonZeroU32::MIN, text.as_bytes())],
                &empty(),
                &Untyped,
            )
            .unwrap(),
        ],
    };
    assert!(
        matches!(seal(&folder, VideoStart::None), Err(SealError::Headers(log)) if log == outpost)
    );

    assert!(matches!(
        seal(&Folder { logs: Vec::new() }, VideoStart::None),
        Err(SealError::Empty)
    ));
}

#[test]
fn a_finalized_folder_is_sealed_and_its_segments_deleted() {
    let folder = verbatim_test_temp::TempFolder::new("recording-seal-folder");
    let (core_lines, outpost_lines) = exchange_lines(100, 90);
    let core = core_id(30);
    let outpost = outpost_id(31);
    std::fs::write(
        folder.path().join("core-30-1-1.jsonl"),
        log_text(&core_lines),
    )
    .unwrap();
    std::fs::write(
        folder.path().join("outpost-31-1-1-1.jsonl"),
        log_text(&outpost_lines),
    )
    .unwrap();
    finalize(folder.path(), core, Exit::Code(0), 300, &Untyped).unwrap();

    // One log is not finalized: nothing is sealed or deleted.
    assert!(matches!(
        seal_folder(folder.path(), &Untyped),
        Err(SealFolderError::Unfinalized(logs)) if logs == [outpost]
    ));
    assert!(folder.path().join("core-30-1-1.jsonl").exists());
    assert!(!folder.path().join("recording.jsonl").exists());

    finalize(folder.path(), outpost, Exit::Code(0), 300, &Untyped).unwrap();
    let expected = seal(
        &load_folder(folder.path(), &Untyped).unwrap(),
        VideoStart::None,
    )
    .unwrap()
    .text;
    let sealed = seal_folder(folder.path(), &Untyped).unwrap();
    assert_eq!(std::fs::read_to_string(&sealed).unwrap(), expected);
    assert!(!folder.path().join("core-30-1-1.jsonl").exists());
    assert!(!folder.path().join("outpost-31-1-1-1.jsonl").exists());

    // A segment a run that ended mid-way left behind is deleted, and the
    // sealed file kept.
    std::fs::write(folder.path().join("core-30-1-1.jsonl"), b"left").unwrap();
    assert_eq!(seal_folder(folder.path(), &Untyped).unwrap(), sealed);
    assert!(!folder.path().join("core-30-1-1.jsonl").exists());
    assert_eq!(std::fs::read_to_string(&sealed).unwrap(), expected);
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
                Step::Answer(Appended::Written),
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

/// A log whose segments hold nothing, its process having ended before its
/// recorder wrote the header, is named empty by the loader's check and
/// deleted by finalizing, leaving the folder loadable.
#[test]
fn finalizing_deletes_a_log_that_holds_nothing() {
    let folder = verbatim_test_temp::TempFolder::new("recording-empty");
    let core = core_id(19);
    let path = folder.path().join("core-19-1-1.jsonl");
    std::fs::write(&path, [0; 64]).unwrap();
    let files = crate::load::segment_files(folder.path()).unwrap();
    assert!(crate::load::holds_nothing(&files[&core]).unwrap());
    assert!(load_folder(folder.path(), &Untyped).is_err());
    assert_eq!(
        finalize(folder.path(), core, Exit::Unknown, 9, &Untyped).unwrap(),
        Finalized::Empty
    );
    assert!(!path.exists());
    assert_eq!(load_folder(folder.path(), &Untyped).unwrap().logs, []);
}

/// A reducer's clock read is given as read and written as a `clock` line;
/// a call writes its arguments before it and its answer after.
#[test]
fn a_clock_read_and_a_call_are_written() {
    let (memory, _) = crate::memory::Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    assert_eq!(memory.recorder.now(|| 42), 42);
    let dead = memory.recorder.call(
        "gate",
        Vec::new,
        || true,
        |dead| crate::raw::Raw::Bool(*dead),
    );
    assert!(dead);
    let written = memory.written(&Untyped).unwrap();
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

/// Only the guardian's log holds `exit` lines: Core's shell reads its
/// readers' codes through its recorded process calls
/// (`docs/design/recording.md`, section 7.3).
#[test]
fn an_exit_line_loads_only_in_the_guardians_log() {
    let one = NonZeroU32::MIN;
    let exit = || {
        crate::recorder::Observed::Exit(crate::line::ExitLine {
            pid: one,
            created: crate::line::Got::Read(1),
            code: crate::line::Got::Read(0),
        })
    };
    let (guardian, _) = crate::memory::Memory::start(LogId::Guardian).unwrap();
    guardian.recorder.observe(exit);
    assert!(guardian.log(&Untyped).is_ok());
    let (core, _) = crate::memory::Memory::start(LogId::Core {
        pid: one,
        generation: one,
    })
    .unwrap();
    core.recorder.observe(exit);
    assert!(core.log(&Untyped).is_err());
    let (reader, _) = crate::memory::Memory::start(LogId::Reader {
        role: ReaderRole::Outpost,
        pid: one,
        generation: one,
        peer: NonZeroU64::MIN,
    })
    .unwrap();
    reader.recorder.observe(exit);
    assert!(reader.log(&Untyped).is_err());
}

/// A folder holds segments, Core's sound files and its named files; a
/// reader's or the guardian's sound file, or any other name, is no entry.
#[test]
fn a_folders_entries_are_segments_sounds_and_named_files() {
    use crate::load::Entry;
    assert!(matches!(
        Entry::parse("core-7-2-3.jsonl"),
        Some(Entry::Segment(_))
    ));
    assert!(matches!(
        Entry::parse("speech-core-7-2.wav"),
        Some(Entry::Sound(LogId::Core { .. }))
    ));
    assert_eq!(Entry::parse("video-join.log"), Some(Entry::Named));
    assert_eq!(Entry::parse("speech-guardian.wav"), None);
    assert_eq!(Entry::parse("notes.txt"), None);
}
