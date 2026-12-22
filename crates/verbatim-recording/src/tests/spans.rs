//! The lines that begin and close a thread's spans, as the recorder writes
//! them, and the loader's rules of them
//! (`docs/design/complete-recordings.md`, "Spans").

use std::convert::Infallible;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use verbatim_model::Pid;
use verbatim_windows_calls::api::{
    self, Handled, Heard, Held, LiveTurns, Opened, ProcessApi as _, Recorded, Refusal, Turn,
    UiaCallback, UiaEventApi, UiaSink, Untaken,
};

use super::*;
use crate::api_tests::Fake;
use crate::line::{Backtrace, Due, Ended, Halt, Leaves, Over, PanicCatch, StopWhy, Take};
use crate::memory::Memory;
use crate::recorder::{Carrier, Waits, carrier};

const READER: LogId = LogId::Reader {
    role: ReaderRole::Listener,
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
    peer: NonZeroU64::MIN,
};

thread_local! {
    /// The sink of [`Fake`]'s last focus handler.
    static FOCUS: std::cell::RefCell<Option<UiaSink<String>>> =
        const { std::cell::RefCell::new(None) };
}

fn focused() {
    FOCUS.with_borrow(|sink| {
        sink.as_ref().unwrap().deliver(UiaCallback::Focus {
            sender: "button".to_owned(),
        });
    });
}

/// A focus handler's add calls back once before it returns.
impl UiaEventApi for Fake {
    type Group = String;
    type Handler = String;
    type Focus = String;
    type Sink = UiaSink<String>;

    fn create_event_handler_group(&mut self) -> Result<Result<String, i32>, Infallible> {
        Ok(Err(-1))
    }

    fn add_handler(
        &mut self,
        _: &String,
        _: &Handled,
        _: &String,
        _: api::Route,
        _: UiaSink<String>,
    ) -> Result<Result<String, i32>, Infallible> {
        Ok(Err(-1))
    }

    fn add_event_handler_group(
        &mut self,
        _: &String,
        _: &String,
    ) -> Result<Result<(), i32>, Infallible> {
        Ok(Err(-1))
    }

    fn remove_event_handler_group(
        &mut self,
        _: &String,
        _: &String,
    ) -> Result<Result<(), i32>, Infallible> {
        Ok(Err(-1))
    }

    fn add_focus_handler(
        &mut self,
        _: &String,
        sink: UiaSink<String>,
    ) -> Result<Result<String, i32>, Infallible> {
        FOCUS.set(Some(sink));
        focused();
        Ok(Ok("focus".to_owned()))
    }

    fn remove_focus_handler(&mut self, _: &String) -> Result<Result<(), i32>, Infallible> {
        Ok(Ok(()))
    }
}

/// A focus handler of `sink`'s over `memory`'s recorder, held.
fn heard_by<H: Into<Heard>>(
    memory: &Memory,
    sink: impl Fn(&'static Recorder) -> H + Send + Sync + 'static,
) -> [Held<String>; 2] {
    let recorder = memory.recorder;
    let mut api = Recorded::new(Fake, recorder);
    // The fake's requests are its processes' names.
    let request = api.open(&Pid::of::<1>()).unwrap().unwrap();
    let sink = UiaSink::new(Arc::default(), move |_: UiaCallback<Held<String>>, _| {
        sink(recorder)
    });
    let focus = api.add_focus_handler(&request, sink).unwrap().unwrap();
    [request, focus]
}

fn kinds(log: &Log) -> Vec<&'static str> {
    log.lines.iter().map(|line| line.line.kind.name()).collect()
}

/// A callback inside a call names that call's line, and the answer closes it,
/// with no line of its own; one inside no call, which only Windows' threads
/// run, is closed by an `ended` line naming it.
#[test]
fn a_callback_is_closed_by_its_call_or_by_its_ended_line() {
    let memory = Memory::start(READER).unwrap();
    let registered = heard_by(&memory, |_| ());
    focused();
    drop(registered);
    let log = memory.log().unwrap();
    assert_eq!(
        kinds(&log)[2..],
        [
            "typed",
            "returned",
            "typed",
            "delivered",
            "release",
            "returned",
            "delivered",
            "release",
            "ended",
            "release",
            "release"
        ]
    );
    let insides: Vec<Option<NonZeroU64>> = (log.lines.iter())
        .filter_map(|line| {
            if let Kind::Delivered(delivered) = &line.line.kind {
                Some(delivered.inside)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(insides, [Some(log.lines[4].n), None]);
    let delivered = log.lines[8].n;
    assert_eq!(log.lines[10].line.kind, Kind::Ended(Ended { delivered }));
}

/// An event its sink dropped is a `delivered` line and a `refused` one with
/// why.
#[test]
fn a_dropped_event_says_why() {
    let memory = Memory::start(READER).unwrap();
    let _registered = heard_by(&memory, |_| Heard::Dropped(Refusal::NoApartment));
    let log = memory.log().unwrap();
    assert_eq!(
        kinds(&log)[5..],
        ["delivered", "release", "refused", "returned"]
    );
    let Kind::Refused(refused) = log.lines[7].line.kind else {
        panic!("{:?}", log.lines[7]);
    };
    assert_eq!(refused.why, Refusal::NoApartment);
}

/// A panic inside a callback is its close: neither its `ended` line nor the
/// release of its sender is written as it unwinds, and the thread is in what
/// it was in before.
#[test]
fn a_panic_closes_its_callback_and_writes_nothing_as_it_unwinds() {
    let memory = Memory::start(READER).unwrap();
    let panics = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let told = Arc::clone(&panics);
    let _registered = heard_by(&memory, move |recorder| {
        if told.load(Ordering::Relaxed) {
            recorder.panic(
                ("on purpose", "here"),
                PanicCatch::Caught {
                    edge: "a sink".to_owned(),
                },
                || Backtrace::NotCaptured,
                Waits::ForTheLock,
            );
            panic!("on purpose");
        }
    });
    let before = memory.log().unwrap().lines.len();
    panics.store(true, Ordering::Relaxed);
    assert!(catch_unwind(AssertUnwindSafe(focused)).is_err());
    panics.store(false, Ordering::Relaxed);
    focused();
    let log = memory.log().unwrap();
    assert_eq!(
        kinds(&log)[before..],
        ["delivered", "panic", "delivered", "release", "ended"]
    );
}

/// A thread's timer due before an input, what ends its root with no input,
/// and its loop's end, each by the one call that makes it so.
#[test]
fn a_loops_last_lines_say_what_ended_it() {
    let memory = Memory::clocked(READER, Box::new(|| 77)).unwrap();
    let mut turns = LiveTurns::of_thread(Late, Carrier::of(memory.recorder)).unwrap();
    let item = || api::Stamped::made(api::Stamp::Pass(1), ());
    for due in [None, Some(78), Some(77)] {
        let Ok(((), mut turn)) = Turn::start(&mut turns, item());
        assert_eq!(turn.came(due), Ok(due == Some(77)));
    }
    let Ok(Some(Opened::Timer(_))) = Untaken::<()>::due(60).open(&mut turns) else {
        panic!("its due had come");
    };
    let Ok(()) = api::Halt::Wait(&std::io::Error::from_raw_os_error(6)).open(&mut turns);
    let _after = turns.over(&Over::Stopped("its wait failed".to_owned()));
    let log = memory.log().unwrap();
    assert_eq!(
        kinds(&log)[2..],
        ["take", "take", "take", "due", "take", "halt", "over"]
    );
    assert_eq!(log.lines[5].line.kind, Kind::Due(Due { at: 77 }));
    assert_eq!(log.lines[6].line.kind, Kind::Take(Take::Timer { due: 60 }));
    let Kind::Halt(Halt::Wait(error)) = &log.lines[7].line.kind else {
        panic!("{:?}", log.lines[7]);
    };
    assert_eq!(error.code, Some(6));
}

/// A clock no test here reads past a wake's.
struct Late;

impl api::ClockApi for Late {
    type Unread = Infallible;

    fn now(&mut self) -> Result<u64, Infallible> {
        Ok(77)
    }
}

/// A frame that is not JSON is kept as its bytes, and ends the root.
#[test]
fn a_frame_that_is_not_json_is_kept_as_its_bytes() {
    let memory = Memory::start(READER).unwrap();
    let mut turns = LiveTurns::of_thread(Late, Carrier::of(memory.recorder)).unwrap();
    let mut next = NonZeroU32::MIN;
    let body = vec![b'{', 0xff];
    let mut frames = api::Frames::read(&mut next, vec![body.clone()]);
    let Ok(Some((_, _))) = frames.open(&mut turns) else {
        panic!("one frame");
    };
    let log = memory.log().unwrap();
    let place = NonZeroU32::MIN;
    assert_eq!(
        log.lines[2].line.kind,
        Kind::Halt(Halt::NotJson { place, body })
    );
}

/// A loop held open by a guard is over as the guard goes, unless it unwinds.
#[test]
fn a_loops_guard_ends_it_but_in_an_unwind() {
    let memory = Memory::start(READER).unwrap();
    let start = || Carrier::<carrier::Start>::of(memory.recorder);
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        let _loop = start().until_dropped();
        panic!("on purpose");
    }));
    assert!(unwound.is_err());
    assert_eq!(memory.log().unwrap().lines.len(), 2, "nothing written");
    drop(start().until_dropped());
    let log = memory.log().unwrap();
    assert_eq!(log.lines[2].line.kind, Kind::Over(Over::Ended));
}

fn input(th: u32) -> Line {
    let item = Json::of(&()).unwrap();
    line(READER, th, 9, Kind::Take(Take::Pass { n: 1, item }))
}

fn own(kind: Kind) -> Line {
    line(READER, 1, 9, kind)
}

fn reader_over() -> Line {
    own(Kind::Over(Over::Reader {
        code: 0,
        why: "the pipe ended".to_owned(),
    }))
}

fn quit() -> Line {
    own(Kind::Stopped(crate::line::Stopped { why: StopWhy::Quit }))
}

fn worker(th: u32) -> Line {
    let start = ThreadStart {
        name: Some(crate::threads::worker(1)),
        ..main_thread()
    };
    line(READER, th, 1, Kind::Thread(start))
}

fn loads(lines: &[Line]) {
    let loaded = load_log(
        READER,
        &[(NonZeroU32::MIN, log_text(lines).as_bytes())],
        &empty(),
    );
    assert!(loaded.is_ok(), "{loaded:?}");
}

/// Each rule of a loop's end, over the log that keeps it and the one that
/// does not.
#[test]
fn the_loader_holds_a_loop_to_its_end() {
    let log = |rest: Vec<Line>| opened_with(READER, rest);
    let over = |th| line(READER, th, 9, Kind::Over(Over::Ended));
    // Ended, or ended by a crash or a cut before its close.
    loads(&log(vec![input(1), reader_over(), quit()]));
    loads(&log(vec![input(1)]));
    loads(&log(vec![input(1), reader_over()]));
    for (rest, why) in [
        (vec![input(1), quit()], "a quit by a thread whose loop"),
        (vec![reader_over(), input(1)], "whose loop is over"),
        (vec![reader_over(), reader_over()], "whose loop is over"),
        (
            vec![worker(2), input(2), input(1), reader_over(), quit()],
            "before thread 2's loop was over",
        ),
    ] {
        let refused = refused(READER, &log(rest));
        assert!(refused.contains(why), "{refused}");
    }
    loads(&log(vec![
        worker(2),
        input(2),
        over(2),
        input(1),
        reader_over(),
        quit(),
    ]));
    // Ended at once, it ends no other.
    let at_once = own(Kind::Over(Over::AtOnce {
        code: 9,
        why: "a defect".to_owned(),
    }));
    loads(&log(vec![worker(2), input(2), input(1), at_once, quit()]));
    // Core goes on after its exit, but takes nothing after a crash.
    loads(&log(vec![
        own(Kind::Over(Over::Exit(Leaves::Quit))),
        input(1),
    ]));
    let crashed = own(Kind::Over(Over::Stopped("a panic".to_owned())));
    let refused = refused(READER, &log(vec![crashed, input(1)]));
    assert!(refused.contains("whose loop is over"), "{refused}");
}

/// A due is an input's just opened, which it had passed; a timer had come;
/// and an event is refused as it is delivered.
#[test]
fn the_loader_holds_a_due_and_a_refusal_to_their_opener() {
    let due = |at| own(Kind::Due(Due { at }));
    let clock = || own(Kind::Clock(Clock { us: 9 }));
    let timer = |due| own(Kind::Take(Take::Timer { due }));
    let refusal = |why| own(Kind::Refused(crate::line::Refused { why }));
    let log = |rest: Vec<Line>| opened_with(READER, rest);
    loads(&log(vec![input(1), due(9), timer(9)]));
    loads(&log(vec![input(1), refusal(Refusal::Abandoned)]));
    for (rest, why) in [
        (vec![due(9)], "a due of 9"),
        (vec![input(1), due(10)], "a due of 10"),
        (vec![input(1), clock(), due(9)], "a due of 9"),
        (vec![timer(10)], "before its due"),
        (
            vec![input(1), refusal(Refusal::InUse)],
            "an event not just delivered",
        ),
    ] {
        let refused = refused(READER, &log(rest));
        assert!(refused.contains(why), "{refused}");
    }
}

/// A callback's span, over a real registration's log changed: with its `ended`
/// line gone, or naming a call it does not run in, it is refused; the same
/// lines after lines lost, which may hold what is missing, load.
#[test]
fn the_loader_holds_a_callback_to_its_span() {
    let memory = Memory::start(READER).unwrap();
    let _registered = heard_by(&memory, |_| ());
    focused();
    focused();
    let good = String::from_utf8(memory.bytes()).unwrap();
    assert!(memory.load_text(&good).is_ok());
    let lines: Vec<&str> = good.split_inclusive('\n').collect();
    let ended = (lines.iter())
        .position(|line| line.contains(r#""ed":"#))
        .unwrap();
    let mut unended = lines.clone();
    unended.remove(ended);
    let error = format!("{:?}", memory.load_text(&unended.concat()).unwrap_err());
    assert!(error.contains("has no `ended` line"), "{error}");
    // Lost with the line before it, it may have been there.
    let gap = lines[ended].split(r#""ed":"#).next().unwrap();
    let gap = format!("{gap}\"gp\":{{\"lost\":1}}}}\n");
    *unended.get_mut(ended - 1).unwrap() = &gap;
    let loaded = memory.load_text(&unended.concat());
    assert!(loaded.is_ok(), "{loaded:?}");
    let elsewhere = good.replace(r#""inside":5"#, r#""inside":3"#);
    assert_ne!(elsewhere, good);
    let error = format!("{:?}", memory.load_text(&elsewhere).unwrap_err());
    assert!(error.contains("not the call its thread is in"), "{error}");
}
