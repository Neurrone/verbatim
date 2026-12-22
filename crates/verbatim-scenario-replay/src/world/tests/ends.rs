//! Where a thread's replay stops with a note, by position alone: past its last
//! turn's last line, and not where a part or a call's answer follows.

use verbatim_recording::line::{Backtrace, Checkpoint, Line, PanicCatch, Part, Returned, Typed};
use verbatim_recording::load::Numbered;
use verbatim_recording::recorder::Waits;
use verbatim_windows_calls::api::route::Route;

use super::lacks::{
    CORE, after, counts, focused, hook, log_of, outpost, over_log, registering, registers,
};
use super::*;
use crate::judge::Note;
use verbatim_recording::load::Log;
use verbatim_windows_calls::api::{HookScope, WinEventApi as _, WinEventSink};

/// `value`, as a line holds it.
fn json(value: &serde_json::Value) -> Json {
    Json::of(value).unwrap()
}

/// Puts each of `kinds`, in order, in the place of one of `log`'s clock
/// lines.
fn in_place_of_clocks(log: &mut Log, kinds: impl IntoIterator<Item = Kind>) {
    let clocks = log.lines.iter_mut();
    let clocks = clocks.filter(|line| matches!(line.line.kind, Kind::Clock(_)));
    for (line, kind) in clocks.zip(kinds) {
        line.line.kind = kind;
    }
}

/// The log `id` of a thread `name` that took `item` and then wrote `kinds`.
fn took(id: LogId, name: &str, item: &serde_json::Value, kinds: Vec<Kind>) -> Log {
    let mut log = log_of(id, name, |recorder| {
        let sent = std::thread::scope(|scope| {
            scope.spawn(|| recorder.send(Route::CoreInbox, item)).join()
        });
        let _ = recorder.take(sent.unwrap());
        for _ in &kinds {
            recorder.clock(1);
        }
    });
    in_place_of_clocks(&mut log, kinds);
    log
}

/// What the replay lists of an open the last turn of `log`'s first thread
/// lacks.
fn lacking_an_open(log: Log) -> (usize, usize, usize) {
    let (turns, judge) = over_log(log);
    enter(&turns);
    assert!(Replayed::new(turns).open(&Pid::of::<7>()).is_err());
    counts(&judge)
}

/// Enters the turn that the last `take` begins.
fn enter(turns: &Turns) {
    let mut world = turns.0.borrow_mut();
    let lines = &world.process().lines;
    let place = lines.iter().rposition(|line| is_take(&line.kind)).unwrap();
    let thread = world.process().thread_of(place).unwrap();
    world.enter(thread, place);
}

/// Whether a line of this kind is a `take`.
fn is_take(kind: &Kind) -> bool {
    matches!(kind, Kind::Take(_))
}

/// A part is written only between two turns, so the turn before one of any
/// thread's is not its last; without it the thread's replay stops with a note.
#[test]
fn a_turn_a_saved_part_follows_is_not_its_threads_last() {
    let state = || json(&serde_json::json!({}));
    let root = || Part::Root {
        threads: Vec::new(),
        parts: Vec::new(),
        state: state(),
    };
    for (id, name, part) in [
        (CORE, threads::CORE.to_owned(), root()),
        (outpost(1), threads::MAIN.to_owned(), root()),
        (
            outpost(1),
            threads::worker(1),
            Part::Worker {
                worker: 1,
                root: NonZeroU64::MIN,
                state: state(),
            },
        ),
        (
            outpost(1),
            threads::REGISTRATIONS.to_owned(),
            Part::Registrations {
                root: NonZeroU64::MIN,
                state: state(),
            },
        ),
    ] {
        let part = Kind::Checkpoint(Checkpoint { minted: 0, part });
        for (kinds, found) in [(vec![part], (1, 0, 0)), (vec![], (0, 0, 1))] {
            let log = took(id, &name, &serde_json::json!("Hooked"), kinds);
            assert_eq!(lacking_an_open(log), found, "{name}");
        }
    }
}

/// A callback inside a call ends at the call's answer, so a read only the
/// replay's callback makes is a miss there, and inside a call that never
/// returned a note, as is that call's own answer, judged after it.
#[test]
fn a_callback_ends_at_its_calls_answer() {
    for (returned, found) in [(true, (1, 0, 0)), (false, (0, 0, 2))] {
        let mut log = registering(1, &[1], returned);
        for line in &mut log.lines {
            if let Kind::Returned(Returned { answer, .. }) = &mut line.line.kind {
                *answer = json(&serde_json::json!(true));
            }
        }
        let (turns, judge) = over_log(log);
        let reads = turns.clone();
        let sink = WinEventSink::new(std::sync::Arc::default(), move |_, _: NonZeroU64| {
            assert!(Replayed::new(reads.clone()).open(&Pid::of::<7>()).is_err());
            Ok(())
        });
        let mut replayed = Replayed::new(turns);
        let set = replayed.set_win_event_hook(0x8005, HookScope::AllProcesses, sink);
        assert_eq!(set.is_ok(), returned);
        assert_eq!(counts(&judge), found, "returned {returned}");
    }
}

/// A note fails a recording whose process ended cleanly, but for a call the
/// log holds with no answer, where it says itself that the thread stopped; a
/// call of the same thread's that has a line after it did return, so its
/// missing answer is a miss.
#[test]
fn a_note_fails_where_the_process_ended_cleanly_but_for_an_open_call() {
    for (quits, after, asks_more, found, fails) in [
        (true, false, true, (0, 0, 1), true),
        (false, false, true, (0, 0, 1), false),
        (true, false, false, (0, 0, 1), false),
        (true, true, false, (1, 0, 0), false),
    ] {
        let seven = Pid::of::<7>();
        let mut log = log_of(outpost(1), &threads::worker(1), |recorder| {
            taken(recorder);
            // Holds what it opened to its end, as a thread in a call does.
            let mut api = Recorded::new(Fake::default(), recorder);
            std::mem::forget(api.open(&seven));
            if after {
                recorder.clock(2);
            }
            if quits {
                let main = std::thread::spawn(|| recorder.quits());
                main.join().unwrap();
            }
        });
        if !asks_more {
            let answer = |line: &verbatim_recording::load::Numbered| {
                matches!(line.line.kind, Kind::Returned(_))
            };
            log.lines.retain(|line| !answer(line));
        }
        let (turns, judge) = over_log(log);
        enter(&turns);
        let mut replayed = Replayed::new(turns);
        let _ = replayed.open(&seven);
        if asks_more {
            let _ = replayed.open(&seven);
        }
        assert_eq!(counts(&judge), found, "quits {quits}, after {after}");
        let judge = judge.borrow();
        assert_eq!(judge.notes.iter().any(Note::fails), fails, "{judge:?}");
    }
}

/// A thread that caught its own panic went on past it, whatever its replay
/// does there, so a note past the turn's `panic` line fails nothing, though the
/// process quit; one past the last line of any other turn of the process still
/// does.
#[test]
fn a_note_past_a_caught_panic_fails_nothing_where_the_process_quit() {
    let seven = Pid::of::<7>();
    let log = log_of(outpost(1), &threads::worker(1), |recorder| {
        taken(recorder);
        let mut api = Recorded::new(Fake::default(), recorder);
        api.open(&seven).unwrap().unwrap();
        recorder.panic(
            ("a job's defect", "job.rs:1:1"),
            PanicCatch::Caught {
                edge: "a reader's worker job".to_owned(),
            },
            || Backtrace::NotCaptured,
            Waits::ForTheLock,
        );
        taken(recorder);
        let main = std::thread::spawn(|| recorder.quits());
        main.join().unwrap();
    });
    let (turns, judge) = over_log(log);
    let takes: Vec<(usize, _)> = {
        let world = turns.0.borrow();
        let process = world.process();
        let takes = process.lines.iter().enumerate();
        let takes = takes.filter(|(_, line)| is_take(&line.kind));
        takes
            .map(|(place, _)| (place, process.thread_of(place).unwrap()))
            .collect()
    };
    let mut replayed = Replayed::new(turns.clone());
    for (at, (panicked, (place, thread))) in [true, false].into_iter().zip(takes).enumerate() {
        turns.0.borrow_mut().enter(thread, place);
        if panicked {
            assert!(replayed.open(&seven).unwrap().is_ok());
        }
        assert!(replayed.open(&Pid::of::<8>()).is_err());
        assert_eq!(counts(&judge), (0, 0, at + 1), "panicked {panicked}");
        let judge = judge.borrow();
        assert_eq!(judge.notes[at].fails(), !panicked, "{judge:?}");
    }
}

/// A callback inside a call that another callback makes ends before that call's
/// answer, and the outer one goes on: what the outer one lacks then is judged
/// by where the outer one ends, at its own call's answer.
#[test]
fn a_callback_goes_on_past_one_delivered_inside_its_own_call() {
    let (seven, eight) = (Pid::of::<7>(), Pid::of::<8>());
    let mut log = log_of(outpost(1), threads::REGISTRATIONS, |recorder| {
        let mut api = Recorded::new(Fake::default(), recorder);
        std::mem::forget(api.open(&seven));
        std::mem::forget(api.open(&seven));
        recorder.clock(1);
        recorder.clock(1);
    });
    let mut first = log.lines.iter();
    let first = first.position(|line| matches!(line.line.kind, Kind::Typed(_)));
    let written = log.lines.split_off(first.unwrap());
    let [registering, registered, opening, opened, outer, inner] = written.as_slice() else {
        panic!("two calls, their answers and two clock reads: {written:?}");
    };
    // The registration, the outer callback inside it, the open that callback
    // makes, and the inner callback inside the open.
    let answered = |line: &Numbered, call: NonZeroU64, answer: Option<Json>| {
        let Kind::Returned(returned) = &line.line.kind else {
            panic!("an answer: {line:?}");
        };
        let answer = answer.unwrap_or_else(|| returned.answer.clone());
        Kind::Returned(Returned { call, answer })
    };
    let begins = registering.n;
    let opens = begins.saturating_add(2);
    let set = json(&serde_json::json!(true));
    for (line, kind) in [
        (registering, Kind::Typed(Typed(registers(1)))),
        (outer, focused((1, 1), Some(begins))),
        (opening, opening.line.kind.clone()),
        (inner, focused((2, 2), Some(opens))),
        (opened, answered(opened, opens, None)),
        (registered, answered(registered, begins, Some(set))),
    ] {
        let line = Line {
            kind,
            ..line.line.clone()
        };
        let line = after(&log, line);
        log.lines.push(line);
    }
    let (turns, judge) = over_log(log);
    let heard = Rc::new(RefCell::new(0));
    let inner = {
        let heard = Rc::clone(&heard);
        WinEventSink::new(std::sync::Arc::default(), move |_, _: NonZeroU64| {
            *heard.borrow_mut() += 1;
            Ok(())
        })
    };
    turns.0.borrow_mut().hooks.insert(hook(2), Rc::new(inner));
    let calls = turns.clone();
    let outer = {
        let heard = Rc::clone(&heard);
        WinEventSink::new(std::sync::Arc::default(), move |_, _: NonZeroU64| {
            let mut replayed = Replayed::new(calls.clone());
            assert!(replayed.open(&seven).unwrap().is_ok());
            assert_eq!(*heard.borrow(), 1, "the inner one ran inside the open");
            assert!(replayed.open(&eight).is_err());
            *heard.borrow_mut() += 1;
            Ok(())
        })
    };
    let mut replayed = Replayed::new(turns);
    let set = replayed.set_win_event_hook(0x8005, HookScope::AllProcesses, outer);
    assert!(set.is_ok());
    assert_eq!(*heard.borrow(), 2);
    assert_eq!(counts(&judge), (1, 0, 0), "{:?}", judge.borrow());
}
