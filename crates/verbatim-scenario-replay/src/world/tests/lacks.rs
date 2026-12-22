//! What proves that a live thread went on past what the replay does, and what
//! does not: each note, beside the nearest case that is none.

use verbatim_recording::ids::{Dir, PipeId, PipePlace, ReaderRole};
use verbatim_recording::line::{Backtrace, Delivered, Due, Line, Over, PanicCatch, Typed};
use verbatim_recording::load::{Log, Numbered};
use verbatim_recording::recorder::Waits;
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{
    Asked, Callback, HandOff, Hands as _, HookScope, MsaaCallback, Registration, ReplayedTurns,
    Source as _, Stamp, UiaCall, WinEventApi, WinEventSink,
};

use super::*;
use crate::judge::Lack;

/// Core's log.
pub(super) const CORE: LogId = LogId::Core {
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
};

/// An outpost's log, its Core's child `peer`.
pub(super) fn outpost(peer: u64) -> LogId {
    LogId::Reader {
        role: ReaderRole::Outpost,
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
        peer: NonZeroU64::new(peer).unwrap(),
    }
}

/// Core's first message to the outpost `peer`.
fn message_to(peer: u64) -> PipePlace {
    PipePlace {
        pipe: PipeId {
            child: outpost(peer),
            dir: Dir::ToChild,
        },
        place: NonZeroU32::MIN,
    }
}

/// The log `id` of the lines `write` wrote on its thread `name`.
pub(super) fn log_of(id: LogId, name: &str, write: impl FnOnce(&'static Recorder) + Send) -> Log {
    let memory = Memory::start(id).unwrap();
    let recorder = memory.recorder;
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().name(name.to_owned());
        let writes = thread.spawn_scoped(scope, move || write(recorder));
        writes.unwrap().join().unwrap();
    });
    memory.log().unwrap()
}

/// The world over `log`, in the first turn of the thread [`log_of`] wrote it on, with its
/// judge.
pub(super) fn over_log(log: Log) -> (Turns, Rc<RefCell<Judge>>) {
    let process = Process::of(log);
    // Numbered after the one that started the log.
    let thread = *process.threads.keys().nth(1).unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let mut world = World::new(Rc::new(process), Rc::clone(&judge));
    world.from_start(thread);
    (Turns(Rc::new(RefCell::new(world))), judge)
}

/// How many misses, departures and notes `judge` lists.
pub(super) fn counts(judge: &RefCell<Judge>) -> (usize, usize, usize) {
    let judge = judge.borrow();
    (
        judge.misses.len(),
        judge.departures.len(),
        judge.notes.len(),
    )
}

/// Writes a panic, as the hook writes it.
pub(super) fn panics(recorder: &'static Recorder) {
    let backtrace = || Backtrace::NotCaptured;
    let what = ("a defect", "a.rs:1:1");
    recorder.panic(what, PanicCatch::Uncaught, backtrace, Waits::ForTheLock);
}

/// A recorded line the replay uses only after it made a call the turn lacks
/// proves, as one it never uses does, that the live thread went on without
/// that call: it is a note only past the last.
#[test]
fn a_lack_before_a_line_used_later_is_listed() {
    let (seven, eight) = (Pid::of::<7>(), Pid::of::<8>());
    for (calls, found) in [([eight, seven], (1, 0, 0)), ([seven, eight], (0, 0, 1))] {
        let (turns, judge) = replaying_to(false, |mut api| {
            api.open(&seven).unwrap().unwrap();
        });
        let mut replayed = Replayed::new(turns);
        for call in calls {
            let _ = replayed.open(&call);
        }
        assert_eq!(counts(&judge), found, "{calls:?}");
    }
}

/// A message of Core's to a reader whose `send` its turn lacks departs, and is
/// a note only past the last line of its thread's last turn: before the
/// recorded message to another reader, or in a turn another follows, it is
/// listed.
#[test]
fn a_message_with_no_recorded_send_is_listed() {
    for (written, went_on, found) in [
        ([1, 2], false, (0, 1, 0)),
        ([2, 1], false, (0, 0, 1)),
        ([2, 1], true, (0, 1, 0)),
    ] {
        let (turns, judge) = over_log(log_of(CORE, threads::CORE, |recorder| {
            recorder.pipe_send(message_to(2));
            if went_on {
                taken(recorder);
            }
        }));
        for peer in written {
            turns.0.borrow_mut().match_pipe_send(message_to(peer));
        }
        assert_eq!(
            counts(&judge),
            found,
            "{written:?}, went on {went_on}: {:?}",
            judge.borrow()
        );
    }
}

/// A reader's message to Core past the ones its turn recorded departs in a
/// turn another follows, as Core's does to a reader, and is a note only past
/// the last line of its thread's last turn; it is given no place on the pipe.
#[test]
fn a_readers_extra_last_message_is_listed() {
    let sent = PipePlace {
        pipe: PipeId {
            child: outpost(1),
            dir: Dir::ToCore,
        },
        place: NonZeroU32::MIN,
    };
    for (went_on, found) in [(true, (0, 1, 0)), (false, (0, 0, 1))] {
        let (turns, judge) = over_log(log_of(outpost(1), threads::MAIN, |recorder| {
            recorder.pipe_send(sent);
            if went_on {
                taken(recorder);
            }
        }));
        let mut world = turns.0.borrow_mut();
        let second = sent.place.saturating_add(1);
        assert!(world.unwritten(sent.place).is_none());
        assert!(world.unwritten(second).is_none());
        assert_eq!(world.wrote(), [Some(sent.place), None]);
        drop(world);
        assert_eq!(
            counts(&judge),
            found,
            "went on {went_on}: {:?}",
            judge.borrow()
        );
    }
}

/// What Core's thread sends after its own panic, as its end does, is held
/// against what the live one sent there: a recorded act the replay never makes
/// is a miss, and one it lacks is a note only where the live one sent nothing.
/// Neither says anything of how far the work that panicked went.
#[test]
fn the_keys_core_sends_after_its_panic_are_checked() {
    for (recorded, replayed, found) in [
        (Some(true), Some(true), (0, 0, 0)),
        (Some(true), Some(false), (2, 0, 0)),
        (Some(true), None, (1, 0, 0)),
        (None, Some(true), (0, 0, 1)),
    ] {
        let (turns, judge) = over_log(log_of(CORE, threads::CORE, |recorder| {
            panics(recorder);
            if let Some(pressed) = recorded {
                let mut api = Recorded::new(Fake::default(), recorder);
                api.send_keys(&right_arrow(pressed)).unwrap();
            }
        }));
        turns.0.borrow().lacks(Lack::Clock);
        assert_eq!(counts(&judge), (0, 0, 1), "{:?}", judge.borrow());
        judge.borrow_mut().notes.clear();
        turns.0.borrow_mut().unwound();
        if let Some(pressed) = replayed {
            let _ = Replayed::new(turns.clone()).send_keys(&right_arrow(pressed));
        }
        turns.0.borrow().every_line_used();
        assert_eq!(counts(&judge), found, "{recorded:?}, {replayed:?}");
    }
}

/// What a reader's thread did past its panic, as its stack unwound, the replay
/// does not run again, so it lists none of it but what the thread handed on.
#[test]
fn what_a_readers_thread_did_past_its_panic_is_not_awaited() {
    for (hands_on, found) in [(false, (0, 0, 0)), (true, (0, 1, 0))] {
        let name = threads::worker(1);
        let (turns, judge) = over_log(log_of(outpost(1), &name, |recorder| {
            panics(recorder);
            let mut api = Recorded::new(Fake::default(), recorder);
            api.send_keys(&right_arrow(true)).unwrap();
            if hands_on {
                let _ = recorder.send(Route::ToSpeech, "item");
            }
        }));
        turns.0.borrow().every_line_used();
        assert_eq!(counts(&judge), found, "{:?}", judge.borrow());
    }
}

/// A take of a turn never run, a callback never delivered and a refusal never
/// met are each listed: the first two changed what the later inputs reacted
/// to.
#[test]
fn an_unused_take_callback_or_refusal_is_listed() {
    let (turns, judge) = replaying_lines(taken);
    ended(&turns);
    assert_eq!(counts(&judge), (1, 0, 0), "a take: {:?}", judge.borrow());

    let mut log = log_of(CORE, threads::CORE, |recorder| {
        recorder.clock(1);
        taken(recorder);
    });
    let mut lines = log.lines.iter_mut();
    let clock = lines.find(|line| matches!(line.line.kind, Kind::Clock(_)));
    clock.unwrap().line.kind = focused((1, 1), None);
    let (turns, judge) = over_log(log);
    ended(&turns);
    assert_eq!(
        counts(&judge),
        (1, 0, 0),
        "a callback: {:?}",
        judge.borrow()
    );

    let (turns, judge) = replaying_lines(|recorder| {
        let mut api = Recorded::new(Fake { opened: 1 }, recorder);
        assert!(api.abandoned().unwrap());
    });
    ended(&turns);
    assert_eq!(counts(&judge), (0, 1, 0), "a refusal: {:?}", judge.borrow());
}

/// What Core's thread posts to its own inbox comes from outside its turns, as
/// the route says, whatever it posts, and the replay never posts it: it is not
/// awaited, and proves nothing of a call the turn lacks. What a turn of its own
/// hands on is both.
#[test]
fn what_core_posts_from_outside_its_turns_is_not_awaited() {
    for (route, posted, outside) in [
        (
            Route::CoreInbox,
            serde_json::json!({ "ReleaseHeldKeys": "GuiLoopEnded" }),
            true,
        ),
        (Route::CoreInbox, serde_json::json!({ "Unwaited": 1 }), true),
        (Route::SoundWords, serde_json::json!("words"), true),
        (Route::ToSpeech, serde_json::json!("words"), false),
    ] {
        let (turns, judge) = over_log(log_of(CORE, threads::CORE, |recorder| {
            let _ = recorder.send(route, &posted);
        }));
        turns.0.borrow().every_line_used();
        let awaited = usize::from(!outside);
        assert_eq!(counts(&judge), (0, awaited, 0), "{posted}");
        assert!(Replayed::new(turns).open(&Pid::of::<7>()).is_err());
        assert_eq!(
            counts(&judge),
            (awaited, awaited, 1 - awaited),
            "{posted}: a call it lacks"
        );
    }
}

/// The id of the hook `n` of the log's first thread.
pub(super) fn hook(n: u32) -> ObjectId {
    format!("o1.{n}").parse().unwrap()
}

/// The `delivered` line of the event `trace`, a callback of [`hook`] `n`'s
/// inside the call at line `inside`, if it is inside one.
pub(super) fn focused((n, trace): (u32, u64), inside: Option<NonZeroU64>) -> Kind {
    Kind::Delivered(Delivered {
        to: hook(n),
        callback: Callback::Msaa(MsaaCallback::WinEvent {
            event: 0x8005,
            window: 0x10,
            object: 0,
            child: 0,
            thread: 3,
            time: 99,
        }),
        trace: NonZeroU64::new(trace).unwrap(),
        inside,
    })
}

/// The registration of a focus hook, [`hook`] `n`.
pub(super) fn registers(n: u32) -> Call {
    Call::Registration(Registration::Sink {
        asked: Asked::WinEvent {
            event: 0x8005,
            process: HookScope::AllProcesses,
        },
        id: hook(n),
    })
}

/// `line`, numbered after `log`'s last.
pub(super) fn after(log: &Log, line: Line) -> Numbered {
    let last = log.lines.last().unwrap().n.get();
    Numbered {
        n: NonZeroU64::new(last + 1).unwrap(),
        line,
    }
}

/// A log of one registration, of the [`hook`] `of`, on a thread whose last turn it is, with a
/// callback inside it for each of `inside`, of that [`hook`], its events
/// numbered from 1, and its answer where it `returned`: a recorded open and
/// clock reads, each changed to what stands in its place.
pub(super) fn registering(of: u32, inside: &[u32], returned: bool) -> Log {
    let mut log = log_of(outpost(1), threads::REGISTRATIONS, |recorder| {
        let mut api = Recorded::new(Fake::default(), recorder);
        api.open(&Pid::of::<7>()).unwrap().unwrap();
        for _ in inside {
            recorder.clock(1);
        }
    });
    let at = |log: &Log, is: fn(&Kind) -> bool| {
        let line = log.lines.iter().position(|line| is(&line.line.kind));
        line.unwrap()
    };
    let call = at(&log, |kind| matches!(kind, Kind::Typed(_)));
    log.lines[call].line.kind = Kind::Typed(Typed(registers(of)));
    let number = Some(log.lines[call].n);
    let answer = at(&log, |kind| matches!(kind, Kind::Returned(_)));
    let answer = log.lines.remove(answer).line;
    let clocks = log.lines.iter_mut();
    let clocks = clocks.filter(|line| matches!(line.line.kind, Kind::Clock(_)));
    for ((line, hook), trace) in clocks.zip(inside).zip(1..) {
        line.line.kind = focused((*hook, trace), number);
    }
    // What the open made is let go where the registration's thread is not.
    let released = |line: &Numbered| matches!(line.line.kind, Kind::Release(_));
    log.lines.retain(|line| !released(line));
    if returned {
        let answer = after(&log, answer);
        log.lines.push(answer);
    }
    log
}

/// A registration that never returned keeps its sink under the id its line
/// holds, though Windows ran one of a hook set before first inside
/// it: each event goes to its own hook's sink. The callbacks inside it are no
/// proof that it returned.
#[test]
fn a_callback_inside_an_open_registration_goes_to_its_own_sink() {
    for inside in [[1, 2], [2, 1]] {
        let (turns, judge) = over_log(registering(2, &inside, false));
        let heard = Rc::new(RefCell::new(Vec::new()));
        let sink = |of: u32| {
            let heard = Rc::clone(&heard);
            WinEventSink::new(std::sync::Arc::default(), move |_, number: NonZeroU64| {
                heard.borrow_mut().push((of, number.get()));
                Ok(())
            })
        };
        let set_before = Rc::new(sink(1));
        turns.0.borrow_mut().hooks.insert(hook(1), set_before);
        let mut replayed = Replayed::new(turns.clone());
        let set = replayed.set_win_event_hook(0x8005, HookScope::AllProcesses, sink(2));
        assert!(set.is_err(), "it never returned");
        assert_eq!(*heard.borrow(), [(inside[0], 1), (inside[1], 2)]);
        turns.0.borrow().every_line_used();
        assert_eq!(counts(&judge), (0, 0, 1), "{:?}", judge.borrow());
    }
}

/// A hand-off of a test's callback, on the route it holds.
#[derive(serde::Serialize)]
#[serde(transparent)]
struct Told(&'static str, #[serde(skip)] Route);

impl HandOff for Told {
    fn route(&self) -> Route {
        self.1
    }
}

/// Has [`hook`] 1's sink hand on an event on `route` at the callback of event 1,
/// and gives the numbers of the lines the hand-offs were matched to.
fn hands_on(turns: &Turns, route: Route) -> (WinEventSink, Rc<RefCell<Vec<Stamp>>>) {
    let matched = Rc::new(RefCell::new(Vec::new()));
    let (into, by) = (Rc::clone(&matched), ReplayedTurns(turns.clone()));
    let sink = WinEventSink::new(std::sync::Arc::default(), move |_, number: NonZeroU64| {
        if number == NonZeroU64::MIN {
            into.borrow_mut()
                .push(by.send(Told("an event", route)).stamp());
        }
        Ok(())
    });
    (sink, matched)
}

/// What a callback hands on is matched as it runs, before the call it runs
/// inside returns: one the recording lacks is listed where any line past the
/// callback's shows that the live one ended without it, and a note only where
/// none does. Each call that never returned adds a note of its own.
#[test]
fn what_a_callback_hands_on_is_judged_by_what_followed_the_callback() {
    for (inside, returned, found) in [
        (vec![1], false, (0, 0, 2)),
        (vec![1], true, (0, 1, 0)),
        (vec![1, 1], false, (0, 1, 1)),
    ] {
        let (mut turns, judge) = over_log(registering(1, &inside, returned));
        let (sink, matched) = hands_on(&turns, Route::CallbackToRoot);
        turns.hooked(hook(1), sink);
        let _ = turns.answer(&registers(1));
        assert_eq!(*matched.borrow(), [Stamp::Off]);
        assert_eq!(
            counts(&judge),
            found,
            "{inside:?}, returned {returned}: {:?}",
            judge.borrow()
        );
    }
}

/// The end of the registrations, which the registration thread makes after its
/// last turn, is held against the recorded one: a call of it the replay never
/// makes is listed, and so is one the recording lacks before a recorded one;
/// one past the last is a note.
#[test]
fn the_registrations_end_is_held_against_the_recorded_one() {
    let removes_all = || Call::Uia(UiaCall::RemoveAllEventHandlers {});
    for (recorded, returned, replayed, found) in [
        (vec![removes_all()], true, vec![removes_all()], (0, 0, 0)),
        (vec![removes_all()], true, vec![], (0, 1, 0)),
        (
            vec![removes_all()],
            true,
            vec![registers(1), removes_all()],
            (1, 0, 0),
        ),
        (
            vec![removes_all()],
            true,
            vec![removes_all(), registers(1)],
            (0, 0, 1),
        ),
        (
            vec![registers(1)],
            true,
            vec![registers(1), removes_all()],
            (0, 0, 1),
        ),
        (vec![removes_all()], false, vec![removes_all()], (0, 0, 1)),
    ] {
        let mut log = log_of(outpost(1), threads::REGISTRATIONS, |recorder| {
            taken(recorder);
            let mut api = Recorded::new(Fake::default(), recorder);
            for _ in &recorded {
                api.open(&Pid::of::<7>()).unwrap().unwrap();
            }
        });
        let mut calls = recorded.iter();
        for line in &mut log.lines {
            if let Kind::Typed(typed) = &mut line.line.kind {
                typed.0 = calls.next().unwrap().clone();
            }
        }
        if !returned {
            // The log ends inside the call.
            let answer = |line: &Numbered| matches!(line.line.kind, Kind::Returned(_));
            log.lines
                .truncate(log.lines.iter().position(answer).unwrap());
        }
        let (turns, judge) = over_log(log);
        let mut world = turns.0.borrow_mut();
        let is_take = |line: &Line| matches!(line.kind, Kind::Take(_));
        let take = world.process().lines.iter().position(is_take).unwrap();
        let thread = world.process().thread_of(take).unwrap();
        world.enter(thread, take);
        assert!(world.enter_end());
        for call in &replayed {
            let _ = world.typed(call);
            if let Some((call, asked)) = world.unreturned.take() {
                world.left_unreturned(call, asked);
            }
        }
        world.every_line_used();
        assert_eq!(
            counts(&judge),
            found,
            "{recorded:?}, returned {returned}, replayed {replayed:?}: {:?}",
            judge.borrow()
        );
    }
}

/// What a callback hands on is matched among its own lines, inside the call it
/// runs in, and is then no proof that the live thread went on past the call; a
/// hand-off after the call is, and is no callback's.
#[test]
fn what_a_callback_hands_on_is_matched_inside_its_call() {
    for (inside_the_call, found) in [(true, (0, 0, 1)), (false, (1, 1, 0))] {
        let mut log = registering(1, &[1], true);
        let hand_off = log_of(CORE, threads::CORE, |recorder| {
            let _ = recorder.send(Route::CallbackToRoot, "an event");
        });
        let mut line = log.lines.last().unwrap().line.clone();
        let is_send = |line: &&Numbered| matches!(line.line.kind, Kind::Send(_));
        line.kind = hand_off
            .lines
            .iter()
            .find(is_send)
            .unwrap()
            .line
            .kind
            .clone();
        let mut line = after(&log, line);
        if inside_the_call {
            // The hand-off takes the answer's place, and the answer its.
            let answer = log.lines.last_mut().unwrap();
            std::mem::swap(&mut answer.line, &mut line.line);
        }
        log.lines.push(line);
        let (mut turns, judge) = over_log(log);
        let (sink, matched) = hands_on(&turns, Route::CallbackToRoot);
        turns.hooked(hook(1), sink);
        let _ = turns.answer(&registers(1));
        let by = matched.borrow();
        assert_eq!(
            matches!(by.as_slice(), [Stamp::Line(_)]),
            inside_the_call,
            "{by:?}"
        );
        turns.0.borrow().lacks(Lack::Clock);
        assert_eq!(counts(&judge), found, "{:?}", judge.borrow());
    }
}

/// A reader's own end is held against its main thread's `over` line: the same
/// code is no difference, another departs, and with none, as where the process
/// was killed, the end is a note.
#[test]
fn a_readers_own_end_is_held_against_its_over_line() {
    for (over, found) in [
        (Some(3), (0, 0, 0)),
        (Some(0), (0, 1, 0)),
        (None, (0, 0, 1)),
    ] {
        let (turns, judge) = over_log(log_of(outpost(1), threads::MAIN, |recorder| {
            recorder.input();
            if let Some(code) = over {
                let why = "its end".to_owned();
                recorder.line(&Kind::Over(Over::Reader { code, why }));
            }
        }));
        let mut world = turns.0.borrow_mut();
        let is_take = |line: &Line| matches!(line.kind, Kind::Take(_));
        let take = world.process().lines.iter().position(is_take).unwrap();
        let thread = world.process().thread_of(take).unwrap();
        world.enter(thread, take);
        world.reader_ended(3, ("the outpost", "its defect".to_owned()));
        assert_eq!(counts(&judge), found, "over {over:?}");
    }
}

/// Whether the thread's due is stepped before an input is what its log says: at
/// its `due` line, where its own has come, and never without one; a due other
/// than the line's, and one that had come with no line, are listed.
#[test]
fn a_due_is_stepped_where_the_log_holds_its_line() {
    for (recorded, replayed, steps, departs) in [
        (Some(0), Some(0), true, 0),
        (Some(0), Some(u64::MAX), false, 1),
        (Some(0), None, false, 1),
        (None, Some(0), false, 1),
        (None, Some(u64::MAX), false, 0),
        (None, None, false, 0),
    ] {
        let (mut turns, judge) = over_log(log_of(outpost(1), threads::MAIN, |recorder| {
            recorder.input();
            if let Some(at) = recorded {
                recorder.line(&Kind::Due(Due { at }));
            }
        }));
        let take = {
            let world = turns.0.borrow();
            let mut lines = world.process().lines.iter();
            lines.position(|line| matches!(line.kind, Kind::Take(_)))
        }
        .unwrap();
        let thread = turns.0.borrow().process().thread_of(take).unwrap();
        turns.0.borrow_mut().enter(thread, take);
        assert_eq!(turns.due(replayed), steps, "{recorded:?}, {replayed:?}");
        turns.0.borrow().every_line_used();
        assert_eq!(counts(&judge), (0, departs, 0), "{:?}", judge.borrow());
    }
}
