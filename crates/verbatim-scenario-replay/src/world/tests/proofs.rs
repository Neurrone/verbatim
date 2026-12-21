//! Which recorded line proves that a live thread's last turn went on past what
//! the replay does ([`crate::proof`]): each kind of proof, beside the nearest
//! line that is none.

use verbatim_core_shell_logic::inbox::Control;
use verbatim_recording::line::{Checkpoint, KeyRecord, Part, Returned};
use verbatim_windows_calls::api::route::Route;

use super::lacks::{CORE, after, counts, focused, hook, log_of, outpost, over_log, registering};
use super::*;
use crate::recording::TurnEnd;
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
/// lacks, that turn entered at the line `begins` says begins it.
fn lacking_an_open(log: Log, begins: fn(&Kind) -> bool) -> (usize, usize, usize) {
    let (turns, judge) = over_log(log);
    enter(&turns, begins);
    assert!(Replayed::new(turns).open(&Pid::of::<7>()).is_err());
    counts(&judge)
}

/// Enters the turn begun by the last line `begins` says begins one.
fn enter(turns: &Turns, begins: fn(&Kind) -> bool) {
    let mut world = turns.0.borrow_mut();
    let lines = &world.process().lines;
    let place = lines.iter().rposition(|line| begins(&line.kind)).unwrap();
    let thread = world.process().thread_of(place).unwrap();
    let callback = is_delivered(&world.process().lines[place].kind);
    world.enter(thread, place);
    if callback {
        assert!(world.number_of(place).is_some());
    }
}

/// Whether a line of this kind is a `take`.
fn is_take(kind: &Kind) -> bool {
    matches!(kind, Kind::Take(_))
}

/// Whether a line of this kind is a callback's.
fn is_delivered(kind: &Kind) -> bool {
    matches!(kind, Kind::Delivered(_))
}

/// A part is written only between two turns, so one of any thread's proves
/// that its last turn ended; without it the turn may have stopped anywhere.
#[test]
fn a_saved_part_proves_that_its_threads_last_turn_ended() {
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
                state: state(),
            },
        ),
        (
            outpost(1),
            threads::REGISTRATIONS.to_owned(),
            Part::Registrations { state: state() },
        ),
    ] {
        let part = Kind::Checkpoint(Checkpoint { minted: 0, part });
        for (kinds, found) in [(vec![part], (1, 0, 0)), (vec![], (0, 0, 1))] {
            let log = took(id, &name, &serde_json::json!("Hooked"), kinds);
            assert_eq!(lacking_an_open(log, is_take), found, "{name}");
        }
    }
}

/// A key's record, as the hook writes one.
fn key() -> Kind {
    Kind::Key(KeyRecord {
        seq: Some(1),
        arrived: 1,
        vk: 0x41,
        scan: 30,
        flags: 0,
        time: 1,
        extra: 0,
        decision: json(&serde_json::json!("pass")),
        read: json(&serde_json::json!({})),
    })
}

/// Core's thread writes the hook's records as its wait returns, so a `key` line
/// proves that its last turn ended, but where that turn may have written
/// them itself: a child's exit, which may be dumped, a dump asked for, each
/// quit, one whose item a dump's window lost, and a child ended whose exit
/// could not be waited for.
#[test]
fn a_key_proves_that_cores_last_turn_ended_unless_the_turn_drained_it() {
    let control = |control: Control<()>| {
        let control = serde_json::to_value(control).unwrap();
        serde_json::json!({ "Control": control })
    };
    let dump = control(Control::DumpRecorder(()));
    let quit = control(Control::Quit);
    let menu = control(Control::OpenMenu(()));
    for (item, drains) in [
        (serde_json::json!("Hooked"), false),
        (serde_json::json!({ "Ended": 1 }), false),
        (serde_json::json!({ "Unwaited": 1 }), false),
        (menu, false),
        (serde_json::json!({ "Exited": 1 }), true),
        (dump, true),
        (quit, true),
        (serde_json::json!("Quit"), true),
        (serde_json::json!({ "Stop": "Quit" }), true),
    ] {
        let found = if drains { (0, 0, 1) } else { (1, 0, 0) };
        let log = took(CORE, threads::CORE, &item, vec![key()]);
        assert_eq!(lacking_an_open(log, is_take), found, "{item}");
    }

    let mut log = took(
        CORE,
        threads::CORE,
        &serde_json::json!("Hooked"),
        vec![key()],
    );
    log.lines
        .retain(|line| !matches!(line.line.kind, Kind::Send(_)));
    assert_eq!(lacking_an_open(log, is_take), (0, 0, 1), "a lost item");

    let mut log = log_of(CORE, threads::CORE, |recorder| {
        taken(recorder);
        let _ = recorder.send(Route::CoreInbox, serde_json::json!({ "Unwaited": 1 }));
        recorder.clock(1);
    });
    in_place_of_clocks(&mut log, [key()]);
    let (turns, judge) = over_log(log);
    enter(&turns, is_take);
    let mut world = turns.0.borrow_mut();
    let sent = serde_json::json!({ "Unwaited": 1 });
    assert!(world.match_send(Route::CoreInbox, &sent).is_some());
    drop(world);
    assert!(Replayed::new(turns).open(&Pid::of::<7>()).is_err());
    assert_eq!(counts(&judge), (0, 0, 1), "a child whose exit had no wait");
}

/// What a callback hands on is the last thing it does, on UI Automation's
/// threads and the hook thread alike: a second item, or a read, that only the
/// replay's makes is listed where the live one handed one on, and excused where
/// it handed on nothing.
#[test]
fn a_callbacks_own_hand_off_proves_that_it_ended() {
    let item = serde_json::json!("an event");
    for name in ["", threads::EVENTS] {
        for (hands_on, found) in [(true, (0, 1, 0)), (false, (0, 0, 1))] {
            let mut log = log_of(outpost(1), name, |recorder| {
                recorder.clock(1);
                if hands_on {
                    let _ = recorder.send(Route::CallbackToRoot, &item);
                }
            });
            in_place_of_clocks(&mut log, [focused(1, 1)]);
            let (turns, judge) = over_log(log);
            enter(&turns, is_delivered);
            let mut world = turns.0.borrow_mut();
            if hands_on {
                assert!(world.match_send(Route::CallbackToRoot, &item).is_some());
            }
            assert!(world.match_send(Route::CallbackToRoot, &item).is_none());
            assert_eq!(counts(&judge), found, "{name:?}, handed on {hands_on}");
        }
    }
}

/// The same of a callback that ran inside a registration that never returned,
/// whose items are matched after that call.
#[test]
fn a_hand_off_inside_a_call_proves_that_its_callback_ended() {
    let item = serde_json::json!("an event");
    for (hands_on, found) in [(true, (0, 1, 0)), (false, (0, 0, 1))] {
        let mut log = registering(&[1], false);
        if hands_on {
            let sent = log_of(CORE, threads::CORE, |recorder| {
                let _ = recorder.send(Route::CallbackToRoot, &item);
            });
            let mut sent = sent.lines.into_iter().map(|line| line.line.kind);
            let mut line = log.lines.last().unwrap().line.clone();
            line.kind = sent.find(|kind| matches!(kind, Kind::Send(_))).unwrap();
            let line = after(&log, line);
            log.lines.push(line);
        }
        let (turns, judge) = over_log(log);
        let mut world = turns.0.borrow_mut();
        let _ = world.typed(&super::lacks::registers());
        judge.borrow_mut().excused.clear();
        for delivered in std::mem::take(&mut world.inside) {
            let _ = world.number_of(delivered);
            world.ran.push(delivered);
        }
        if hands_on {
            assert!(
                world
                    .match_heard(NonZeroU64::MIN, Route::CallbackToRoot, &item)
                    .is_some()
            );
        }
        assert!(
            world
                .match_heard(NonZeroU64::MIN, Route::CallbackToRoot, &item)
                .is_none()
        );
        assert_eq!(counts(&judge), found, "handed on {hands_on}");
    }
}

/// A call returns only once the callbacks inside it have ended, so its answer
/// proves that a read only the replay's callback makes was never made live.
#[test]
fn a_calls_answer_proves_that_the_callbacks_inside_it_ended() {
    for (returned, found) in [(true, (1, 0, 0)), (false, (0, 0, 1))] {
        let mut log = registering(&[1], returned);
        for line in &mut log.lines {
            if let Kind::Returned(Returned { answer, .. }) = &mut line.line.kind {
                *answer = json(&serde_json::json!(hook(1).to_string()));
            }
        }
        let (turns, judge) = over_log(log);
        let (reads, listed) = (turns.clone(), Rc::clone(&judge));
        let sink = WinEventSink::new(std::sync::Arc::default(), move |_, _: NonZeroU64| {
            // The call that never returned is judged before.
            listed.borrow_mut().excused.clear();
            assert!(Replayed::new(reads.clone()).open(&Pid::of::<7>()).is_err());
        });
        let mut replayed = Replayed::new(turns);
        let set = replayed.set_win_event_hook(0x8005, HookScope::AllProcesses, sink);
        assert_eq!(set.is_ok(), returned);
        assert_eq!(counts(&judge), found, "returned {returned}");
    }
}

/// Core's main thread holds the processes to ignore before it starts Core's
/// own, so any line of that one's proves that it had: a process held only by
/// the replay is listed, and excused where the log stopped before.
#[test]
fn a_line_of_cores_thread_proves_that_cores_start_finished() {
    for (started, found) in [(true, (1, 0, 0)), (false, (0, 0, 1))] {
        let log = log_of(CORE, threads::MAIN, |recorder| {
            recorder.clock(1);
            if started {
                let core = std::thread::Builder::new().name(threads::CORE.to_owned());
                let runs = core.spawn(move || recorder.clock(2)).unwrap();
                runs.join().unwrap();
            }
        });
        let (turns, judge) = over_log(log);
        assert!(turns.0.borrow_mut().now().is_some());
        assert!(Replayed::new(turns).open(&Pid::of::<7>()).is_err());
        assert_eq!(counts(&judge), found, "Core's thread ran {started}");
    }
}

/// A panic that a reader's main thread met outside its catch is its clean
/// end's, after its last turn, which had therefore ended.
#[test]
fn a_panic_in_a_readers_clean_end_proves_that_its_last_turn_ended() {
    let log = log_of(outpost(1), threads::MAIN, |recorder| {
        taken(recorder);
        super::lacks::panics(recorder);
    });
    let process = Process::of(log);
    let take = process.lines.iter().position(|line| is_take(&line.kind));
    let thread = process.thread_of(take.unwrap()).unwrap();
    let lines = &process.threads[&thread].lines;
    let at = lines.iter().position(|place| Some(*place) == take).unwrap();
    assert_eq!(
        process.turn_end(thread, (at, lines.len())),
        TurnEnd::Finished
    );
}
