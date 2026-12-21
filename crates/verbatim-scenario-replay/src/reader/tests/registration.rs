//! A reader's start and its registration thread in the replay: what the
//! recording holds that the replayed root did not ask, and hooks Windows
//! refused.

use super::*;
use verbatim_windows_calls::api::route::Route;

use verbatim_recording::threads;
use verbatim_windows_calls::api::{HookScope, WinEventApi, WinEventSink};

/// The listener started over a log its main thread wrote by `record`, what
/// its start listed forgotten.
fn started(record: impl FnOnce(&Memory)) -> (Reader, Logged) {
    let logged = world_of(record);
    let (reader, _) = Reader::start(
        &Start::Listener {
            ignored: Vec::new(),
        },
        TRACE.origin(),
        (&logged.world, false),
        (logged.thread, logged.lines[0]),
    )
    .unwrap();
    logged.judge.borrow_mut().misses.clear();
    (reader, logged)
}

/// An item of the registration thread's that its root never asked is a
/// miss, where the recording holds its panic too.
#[test]
fn a_registration_item_never_asked_is_a_miss_though_it_panicked() {
    for panicked in [false, true] {
        let (mut reader, logged) = started(|memory| {
            let recorder = memory.recorder;
            recorder.input();
            // The start's own ask is taken first.
            for content in [
                serde_json::json!({ "Register": null }),
                serde_json::json!({ "Unregister": 1 }),
            ] {
                let asked = recorder.send(Route::RootToRegistration, content);
                recorder.take(asked);
            }
            if panicked {
                let told: Item<Element, FromListener> = Item::RegistrationPanicked;
                let _ = recorder.send(Route::RegistrationToRoot, told);
            }
        });
        let takes: Vec<usize> = {
            let world = logged.world.borrow();
            let lines = &world.process().lines;
            (0..lines.len())
                .filter(|place| matches!(lines[*place].kind, Kind::Take(_)))
                .collect()
        };
        let Reader::Listener(reading, _) = &mut reader else {
            unreachable!("a listener");
        };
        let _ = reading
            .bench
            .register(verbatim_reader_rules_rewrite::bench::Uncaught);
        logged.judge.borrow_mut().misses.clear();
        reader.register((logged.thread, *takes.last().unwrap()));
        let judge = logged.judge.borrow();
        assert!(
            matches!(judge.misses.as_slice(), [miss] if miss.contains("never asked")),
            "panicked {panicked}: {:?}",
            judge.misses
        );
    }
}

/// The registration thread's panic ends the reader as it did the live one,
/// with nothing listed, though the main thread quit after it, which proves
/// that the turn ran to its end.
#[test]
fn a_registration_threads_panic_ends_the_reader_unlisted() {
    let told = || -> Item<Element, FromListener> { Item::RegistrationPanicked };
    let (mut reader, logged) = started(|memory| {
        let recorder = memory.recorder;
        recorder.input();
        let told = recorder.send(Route::RegistrationToRoot, told());
        recorder.take(told);
        recorder.quits();
    });
    let world = &logged.world;
    let place = |is: fn(&Kind) -> bool| {
        let world = world.borrow();
        let lines = &world.process().lines;
        lines.iter().rposition(|line| is(&line.kind)).unwrap()
    };
    let take = place(|kind| matches!(kind, Kind::Take(_)));
    let sent = place(|kind| matches!(kind, Kind::Send(_)));
    let Reader::Listener(reading, _) = &mut reader else {
        unreachable!("a listener");
    };
    reading.given.insert(sent, told());
    *logged.judge.borrow_mut() = Judge::default();
    let kind = world.borrow().process().lines[take].kind.clone();
    let written = reader.main((logged.thread, take), &kind);
    assert!(written.is_empty() && reader.ended(), "{written:?}");
    assert_eq!(*logged.judge.borrow(), Judge::default());
}

/// A hook Windows refused, as the recording holds, ends the replayed
/// listener before its root's start, as it did the live one, with nothing
/// listed.
#[test]
fn a_hook_windows_refused_ends_the_listener_as_recorded() {
    let memory = Memory::start(LISTENER).unwrap();
    let recorder = memory.recorder;
    recorder.input();
    let first = verbatim_reader_rules_rewrite::win_event::LISTENER_EVENTS[0].0;
    std::thread::Builder::new()
        .name(threads::EVENTS.to_owned())
        .spawn(move || {
            let mut api = Recorded::new(crate::world::tests::Fake::default(), recorder);
            super::starts::REFUSES.set(true);
            let sink = WinEventSink::new(std::sync::Arc::default(), |_, _| {});
            let set = api.set_win_event_hook(first, HookScope::AllProcesses, sink);
            assert!(set.unwrap().is_none());
        })
        .unwrap()
        .join()
        .unwrap();
    let process = Process::of(memory.log().unwrap());
    let event = process.named(threads::EVENTS);
    let mut threads = process.threads.iter();
    let main = threads.find(|(thread, _)| Some(**thread) != event);
    let main = main
        .map(|(thread, lines)| (*thread, lines.lines[0]))
        .unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let mut world = World::new(Rc::new(process), Rc::clone(&judge));
    world.deliver_own();
    let world = Rc::new(RefCell::new(world));
    let (reader, written) = Reader::start(
        &Start::Listener {
            ignored: Vec::new(),
        },
        TRACE.origin(),
        (&world, false),
        main,
    )
    .unwrap();
    assert!(written.is_empty() && reader.ended(), "{written:?}");
    let judge = judge.borrow();
    assert_eq!(judge.misses, Vec::<String>::new());
    assert_eq!(judge.departures, Vec::<String>::new());
}
