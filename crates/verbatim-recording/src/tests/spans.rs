//! The lines that begin and close a thread's spans, as the recorder writes
//! them, and the loader's rules of them
//! (`books/dev/src/explanation/design/replay.md`, "Spans").

use std::convert::Infallible;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use verbatim_model::Pid;
use verbatim_windows_calls::api::{
    self, Call, Handled, Held, LiveTurns, Opened, OutsideCall, ProcessApi as _, Recorded, Refusal,
    Turn, UiaCallback, UiaEventApi, UiaSink, Untaken, WindowsCall,
};

use super::*;
use crate::api_tests::Fake;
use crate::line::{
    Backtrace, CoreStop, Due, End, Ended, Exit, Halt, Over, PanicCatch, StopWhy, Take,
};
use crate::load::{Lacks, Numbered, load_sealed_log};
use crate::memory::Memory;
use crate::recorder::testing::TestLines as _;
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
    /// Has [`Fake`]'s focus handler's add panic once its callback returned.
    static PANICS: std::cell::Cell<Option<&'static Recorder>> =
        const { std::cell::Cell::new(None) };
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
        // Windows' own caller catches nothing: what a callback inside a call
        // panics with, its sink catches.
        let _caught = catch_unwind(focused);
        if let Some(recorder) = PANICS.take() {
            panics(recorder);
        }
        Ok(Ok("focus".to_owned()))
    }

    fn remove_focus_handler(&mut self, _: &String) -> Result<Result<(), i32>, Infallible> {
        Ok(Ok(()))
    }
}

/// A focus handler of `sink`'s over `memory`'s recorder, held.
fn heard_by(
    memory: &Memory,
    sink: impl Fn(&'static Recorder) -> Result<(), Refusal> + Send + Sync + 'static,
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
    let registered = heard_by(&memory, |_| Ok(()));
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
            "released",
            "returned",
            "delivered",
            "release",
            "released",
            "ended",
            "release",
            "released",
            "release",
            "released"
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
    let delivered = log.lines[9].n;
    assert_eq!(log.lines[12].line.kind, Kind::Ended(Ended { delivered }));
}

/// An event its sink dropped is a `delivered` line and a `refused` one with
/// why.
#[test]
fn a_dropped_event_says_why() {
    let memory = Memory::start(READER).unwrap();
    let _registered = heard_by(&memory, |_| Err(Refusal::NoApartment));
    let log = memory.log().unwrap();
    assert_eq!(
        kinds(&log)[5..],
        ["delivered", "release", "released", "refused", "returned"]
    );
    let Kind::Refused(refused) = log.lines[8].line.kind else {
        panic!("{:?}", log.lines[8]);
    };
    assert_eq!(refused.why, Refusal::NoApartment);
}

/// A panic inside a callback is its close: neither its `ended` line nor the
/// release of its sender is written as it unwinds, and the thread is in what
/// it was in before.
#[test]
fn a_panic_closes_its_callback_and_writes_nothing_as_it_unwinds() {
    let memory = Memory::start(READER).unwrap();
    let panicking = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let told = Arc::clone(&panicking);
    let _registered = heard_by(&memory, move |recorder| {
        if told.load(Ordering::Relaxed) {
            panics(recorder);
        }
        Ok(())
    });
    let before = memory.log().unwrap().lines.len();
    panicking.store(true, Ordering::Relaxed);
    assert!(catch_unwind(AssertUnwindSafe(focused)).is_err());
    panicking.store(false, Ordering::Relaxed);
    focused();
    let log = memory.log().unwrap();
    assert_eq!(
        kinds(&log)[before..],
        [
            "delivered",
            "panic",
            "delivered",
            "release",
            "released",
            "ended"
        ]
    );
}

/// A thread's timer due before an input, what ends its root with no input,
/// and its loop's end, each by the one call that makes it so.
#[test]
fn a_loops_last_lines_say_what_ended_it() {
    let memory = Memory::clocked(READER, Box::new(|| 77)).unwrap();
    let mut turns = LiveTurns::of_thread(Late, Carrier::of(memory.recorder)).unwrap();
    let item = || api::Stamped::made(api::Stamp::Key { seq: 1, place: 0 }, ());
    for due in [None, Some(78), Some(77)] {
        let Ok(((), mut turn)) = Turn::start(&mut turns, item());
        assert_eq!(turn.came(due), Ok(due == Some(77)));
    }
    let Ok(Some(Opened::Timer(_))) = Untaken::<()>::due(60).open(&mut turns) else {
        panic!("its due had come");
    };
    let Ok(()) = api::Halt::Wait(&std::io::Error::from_raw_os_error(6)).open(&mut turns);
    let _after = turns.over(&Over::Stopped(CoreStop::WaitFailed));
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
    line(
        READER,
        th,
        9,
        Kind::Take(Take::Key {
            seq: 1,
            place: 0,
            item,
        }),
    )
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

fn loads(lines: &[Line]) {
    let loaded = load_log(READER, log_text(lines).as_bytes(), &empty());
    assert!(loaded.is_ok(), "{loaded:?}");
}

/// Nothing a loop does follows its `over` but Core's exit, whose thread goes on
/// to take. A log that holds none, as after a crash, a cut or a panic, loads,
/// and the replay says that the recording ends there.
#[test]
fn the_loader_holds_a_loop_to_its_end() {
    let log = |rest: Vec<Line>| opened_with(READER, rest);
    let core = |over| own(Kind::Over(over));
    loads(&log(vec![input(1), reader_over(), quit()]));
    loads(&log(vec![input(1), reader_over()]));
    loads(&log(vec![input(1), quit()]));
    loads(&log(vec![core(Over::Exit), input(1)]));
    for over in [reader_over(), core(Over::Stopped(CoreStop::Panicked))] {
        for after in [input(1), reader_over()] {
            let refused = refused(READER, &log(vec![over.clone(), after]));
            assert!(refused.contains("whose loop is over"), "{refused}");
        }
    }
}

/// A call that the replay passes over.
fn passed() -> Call {
    serde_json::from_str(r#"["outside no_list no_call"]"#).unwrap()
}

/// A reader's thread lets go of its client and leaves its apartment after its
/// loop, calls that no replayed code makes; any other call is refused there.
#[test]
fn only_what_no_replayed_code_calls_follows_a_loops_end() {
    let log = |call| {
        let typed = own(Kind::Typed(crate::line::Typed(call)));
        opened_with(READER, vec![reader_over(), typed])
    };
    loads(&log(passed()));
    let refused = refused(READER, &log(Call::Windows(WindowsCall::Desktop {})));
    assert!(refused.contains("whose loop is over"), "{refused}");
}

/// A call inside one that no replayed code makes loads, a replayed one or another
/// such, in a turn, in a callback or after the loop's end.
#[test]
fn a_call_inside_one_that_no_replayed_code_makes_loads() {
    fn nested(recorder: &'static Recorder) {
        let outside = Carrier::<carrier::Outside>::of(recorder);
        outside.act(OutsideCall::EndClient, || {
            drop(Recorded::new(Fake, recorder).open(&Pid::of::<1>()));
            outside.act(OutsideCall::LeaveApartment, || ());
        });
    }
    let memory = Memory::start(READER).unwrap();
    memory.recorder.input();
    nested(memory.recorder);
    let _registered = heard_by(&memory, |recorder| {
        nested(recorder);
        Ok(())
    });
    focused();
    drop(Carrier::<carrier::Start>::of(memory.recorder).until_dropped());
    nested(memory.recorder);
    memory.log().unwrap();
}

/// One inside a replayed call is refused, whichever it is, and so is the answer of
/// a call that holds an unanswered one.
#[test]
fn a_call_inside_a_replayed_one_is_refused() {
    let typed = |call| own(Kind::Typed(crate::line::Typed(call)));
    let outside = || typed(passed());
    let replayed = || typed(Call::Windows(WindowsCall::Desktop {}));
    for inner in [outside(), replayed()] {
        let refused = refused(READER, &opened_with(READER, vec![replayed(), inner]));
        assert!(refused.contains("a call inside the call"), "{refused}");
    }
    let first = opened_with(READER, vec![outside(), replayed()]);
    let answer = own(Kind::Returned(crate::line::Returned {
        // The header has no number.
        call: NonZeroU64::new(u64::try_from(first.len()).unwrap() - 1).unwrap(),
        answer: Json::of(&Ok::<(), String>(())).unwrap(),
    }));
    let refused = refused(READER, &[first, vec![answer]].concat());
    assert!(
        refused.contains("not the call its thread is in"),
        "{refused}"
    );
}

/// A panic caught inside a call that no replayed code makes leaves the thread in
/// that call and what it runs inside, each closed as ever; one that unwound it
/// leaves nothing to answer.
#[test]
fn a_panic_caught_inside_a_call_that_no_replayed_code_makes_loads() {
    fn catches(recorder: &'static Recorder) {
        let outside = Carrier::<carrier::Outside>::of(recorder);
        let open = || drop(Recorded::new(Fake, recorder).open(&Pid::of::<2>()));
        outside.act(OutsideCall::EndClient, || {
            for _ in 0..2 {
                let unwound = catch_unwind(AssertUnwindSafe(|| {
                    outside.act(OutsideCall::LeaveApartment, || panics(recorder));
                }));
                assert!(unwound.is_err());
                open();
            }
        });
        open();
    }
    let memory = Memory::start(READER).unwrap();
    memory.recorder.input();
    catches(memory.recorder);
    // In a callback inside a call, then in one of Windows'.
    let _registered = heard_by(&memory, |recorder| {
        catches(recorder);
        Ok(())
    });
    focused();
    memory.recorder.input();
    let outside = Carrier::<carrier::Outside>::of(memory.recorder);
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        outside.act(OutsideCall::EndClient, || panics(memory.recorder));
    }));
    assert!(unwound.is_err());
    memory.recorder.input();
    memory.log().unwrap();
}

/// A panic of a turn once the callback inside its call returned ends that call,
/// and the thread's next input opens; one inside the callback leaves the thread
/// in the call, which is then answered. The `panic` line's input says which.
#[test]
fn a_panic_ends_what_its_input_says_it_was_in() {
    for inside in [false, true] {
        let memory = Memory::start(READER).unwrap();
        let recorder = memory.recorder;
        recorder.input();
        let added = catch_unwind(AssertUnwindSafe(|| {
            heard_by(&memory, move |recorder| {
                if inside {
                    panics(recorder);
                }
                PANICS.set(Some(recorder));
                Ok(())
            })
        }));
        assert_eq!(added.is_ok(), inside);
        recorder.input();
        let log = memory.log().unwrap();
        let panic = if inside { "returned" } else { "take" };
        let at = kinds(&log).iter().position(|kind| *kind == "panic");
        let after = at.and_then(|at| kinds(&log).get(at + 1).copied());
        assert_eq!(after, Some(panic), "{:?}", kinds(&log));
    }
}

/// A panic, its line written as the panic hook writes it.
fn panics(recorder: &Recorder) -> ! {
    recorder.panic(
        ("on purpose", "here"),
        PanicCatch::Caught {
            edge: "a catch".to_owned(),
        },
        || Backtrace::NotCaptured,
        Waits::ForTheLock,
    );
    panic!("on purpose");
}

/// A registration thread that panicked still takes what was asked of it, and
/// its reader, which ends by that panic, ends no other thread's loop: its
/// recording loads whole.
#[test]
fn an_ask_behind_the_registration_threads_panic_loads() {
    let start = ThreadStart {
        name: Some(crate::threads::REGISTRATIONS.to_owned()),
        ..main_thread()
    };
    let panicked = Kind::Panic(Box::new(crate::line::Panic {
        message: "on purpose".to_owned(),
        location: "here".to_owned(),
        catch: PanicCatch::Caught {
            edge: "a registration".to_owned(),
        },
        backtrace: Backtrace::NotCaptured,
        input: NonZeroU64::new(4),
    }));
    loads(&opened_with(
        READER,
        vec![
            line(READER, 2, 1, Kind::Thread(start)),
            input(2),
            line(READER, 2, 9, panicked),
            input(2),
            input(1),
            reader_over(),
            quit(),
        ],
    ));
}

/// A callback's span, over a real registration's log changed: with its `ended`
/// line gone, or naming a call it does not run in, it is refused; the same
/// lines after lines lost, which may hold what is missing, load.
#[test]
fn the_loader_holds_a_callback_to_its_span() {
    let memory = Memory::start(READER).unwrap();
    let _registered = heard_by(&memory, |_| Ok(()));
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

/// A callback's `ended` line in a log that lacks its `delivered`, as one begun in
/// mid-run may, is the close of a span begun before the log; one that names a line
/// the log does not lack, and that its thread is not in, is refused there too.
#[test]
fn a_close_in_a_log_begun_in_mid_run_names_a_line_it_lacks() {
    let memory = Memory::start(READER).unwrap();
    let _registered = heard_by(&memory, |_| Ok(()));
    focused();
    let good = String::from_utf8(memory.bytes()).unwrap();
    let mut log = memory.load_text(&good).unwrap();
    let is_ended = |line: &Numbered| matches!(line.line.kind, Kind::Ended(_));
    let ended = log.lines.iter().position(is_ended).unwrap();
    let mut end = log.lines[ended].clone();
    end.line.th = Origin::Finalizer;
    end.line.kind = Kind::End(End {
        exit: Exit::Unknown,
    });
    log.lines.truncate(ended + 1);
    log.lines.push(end);
    let load = |delivered: NonZeroU64| {
        let mut lines: Vec<Line> = log.lines.iter().map(|line| line.line.clone()).collect();
        lines[ended].kind = Kind::Ended(Ended { delivered });
        // It holds its process's first two lines, then from the `ended` on.
        lines.drain(2..ended);
        let lacks = Some(Lacks {
            first: NonZeroU64::new(3).unwrap(),
            count: log.lines[ended].n.get() - 3,
        });
        load_sealed_log(READER, log.header.clone(), lacks, lines, &empty())
    };
    let Kind::Ended(Ended { delivered }) = log.lines[ended].line.kind else {
        panic!("its `ended` line");
    };
    load(delivered).unwrap();
    for held in [NonZeroU64::MIN, NonZeroU64::MAX] {
        let error = format!("{:?}", load(held).unwrap_err());
        assert!(error.contains("which its thread is not in"), "{error}");
    }
}

/// A release's end names a release that its thread is in, or one whose line was lost;
/// a log may end inside a release, as when its process ended there.
#[test]
fn a_releases_end_names_a_release_of_its_thread() {
    let memory = Memory::start(READER).unwrap();
    let mut api = Recorded::new(Fake, memory.recorder);
    drop(api.open(&Pid::of::<1>()));
    let good = String::from_utf8(memory.bytes()).unwrap();
    let lines: Vec<&str> = good.split_inclusive('\n').collect();
    let at = |key: &str| lines.iter().position(|line| line.contains(key)).unwrap();
    let (release, released) = (at("\"rl\":"), at("\"rd\":"));
    assert_eq!(released, release + 1);
    let cut = memory.load_text(&lines[..released].concat());
    assert!(cut.is_ok(), "{cut:?}");
    let refused = |lines: &[&str]| {
        let error = format!("{:?}", memory.load_text(&lines.concat()).unwrap_err());
        assert!(error.contains("which its thread is not in"), "{error}");
    };
    // Twice, and with no `release` line before it.
    refused(&[&lines[..], &[lines[released]]].concat());
    let mut unbegun = lines.clone();
    unbegun.remove(release);
    refused(&unbegun);
    // Naming a line that was lost, which may have been its release.
    let gap = lines[release].split("\"rl\":").next().unwrap();
    let gap = format!("{gap}\"gp\":{{\"lost\":1}}}}\n");
    let mut lost = lines.clone();
    lost.splice(release - 1..=release, [gap.as_str()]);
    let named = format!("\"rd\":{}", release - 1);
    let end = lines[released].replace(&format!("\"rd\":{release}"), &named);
    assert_ne!(end, lines[released]);
    *lost.last_mut().unwrap() = &end;
    let loaded = memory.load_text(&lost.concat());
    assert!(loaded.is_ok(), "{loaded:?}");
}

/// Lines lost inside a callback leave its thread in it: the answer of a call whose
/// line was lost closes that call alone, and a panic of a callback whose line was
/// lost leaves the call it ran inside open.
#[test]
fn lines_lost_inside_a_callback_leave_its_thread_in_it() {
    let lose = |memory: &Memory, kind: &str| {
        let good = String::from_utf8(memory.bytes()).unwrap();
        assert!(memory.load_text(&good).is_ok());
        let mut lines: Vec<&str> = good.split_inclusive('\n').collect();
        let key = format!("\"{kind}\":");
        let gone = lines.iter().rposition(|line| line.contains(&key)).unwrap();
        let gap = lines[gone].split(&key).next().unwrap();
        let gap = format!("{gap}\"gp\":{{\"lost\":1}}}}\n");
        lines[gone] = &gap;
        // The gap takes a number too, so those after it are one higher than the later
        // releases' ends name.
        let answer = lines.iter().rposition(|line| line.contains("\"a\":"));
        lines.truncate(answer.unwrap() + 1);
        let loaded = memory.load_text(&lines.concat());
        assert!(loaded.is_ok(), "{loaded:?}");
    };
    let calls = Memory::start(READER).unwrap();
    let _registered = heard_by(&calls, |recorder| {
        let mut api = Recorded::new(Fake, recorder);
        drop(api.open(&Pid::of::<2>()));
        Ok(())
    });
    focused();
    lose(&calls, "c");
    let panicked = Memory::start(READER).unwrap();
    let _registered = heard_by(&panicked, |recorder| panics(recorder));
    lose(&panicked, "cb");
}
