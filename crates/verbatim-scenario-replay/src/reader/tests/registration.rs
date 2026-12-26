//! A reader's start and its registration thread in the replay: what the
//! recording holds that the replayed root did not ask, and hooks Windows
//! refused.

use super::*;
use std::convert::Infallible;
use verbatim_windows_calls::api::WindowsApi as _;
use verbatim_windows_calls::api::route::Route;

use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_reader_rules_rewrite::bench::Handed;
use verbatim_reader_rules_rewrite::callbacks::{self, Callbacks, HookCallbacks};
use verbatim_reader_rules_rewrite::event::Listened;
use verbatim_reader_rules_rewrite::shell::{Ending, PanickedOn};
use verbatim_recording::line::{Line, Refused};
use verbatim_recording::recorder::Recorder;
use verbatim_recording::threads;
use verbatim_windows_calls::api::{
    Call, Callback, ClockApi, EventNumbers, Handled, HookScope, MsaaCallback, Refusal, Replayed,
    ReplayedSink, Route as For, Stamp, Stamped, UiaCallback, UiaEventApi, UiaSink, WinEventApi,
    WinEventSink,
};

use crate::reader::hooks::hook_sink;
use crate::world::tests::Fake;

/// The listener started over a log its main thread wrote by `record`, what
/// its start listed forgotten.
pub(super) fn started(record: impl FnOnce(&Memory)) -> (Reader, Logged) {
    let logged = world_of(record);
    let (reader, _) = Reader::start(
        &Start::Listener {
            windows_crash_dumps: false,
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
        let Logged {
            world,
            judge,
            thread,
            lines,
        } = world_started(|memory| {
            let recorder = memory.recorder;
            let asked = serde_json::json!({ "Unregister": 1 });
            let asked = recorder.send(Route::RootToRegistration, asked);
            let registers = std::thread::Builder::new().name(threads::REGISTRATIONS.to_owned());
            let registers = registers.spawn(move || {
                recorder.take(asked);
                if panicked {
                    let told: Item<Element, FromListener> = Item::RegistrationPanicked;
                    let _ = recorder.send(Route::RegistrationToRoot, told);
                }
            });
            registers.unwrap().join().unwrap();
        });
        // An outpost's start asks no registration.
        let start = Start::Outpost {
            windows_crash_dumps: false,
            remote_operations: false,
        };
        let main = (thread, lines[0]);
        let (mut reader, _) = Reader::start(&start, TRACE.origin(), (&world, false), main).unwrap();
        let take = {
            let world = world.borrow();
            let process = world.process();
            let mut lines = process.lines.iter();
            let place = lines.position(|line| matches!(line.kind, Kind::Take(_)));
            (process.thread_of(place.unwrap()).unwrap(), place.unwrap())
        };
        reader.register(take);
        let judge = judge.borrow();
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
        let ending = Ending::Panicked(PanickedOn::Registration);
        recorder.line(&Kind::Over(shell::over(&ending, ReaderEnd::Panicked)));
        recorder.quits();
    });
    let world = &logged.world;
    let place = |is: fn(&Kind) -> bool| {
        let world = world.borrow();
        let lines = &world.process().lines;
        lines.iter().rposition(|line| is(&line.kind)).unwrap()
    };
    let take = place(|kind| matches!(kind, Kind::Take(_)));
    let Reader::Listener(reading, _) = &mut reader else {
        unreachable!("a listener");
    };
    *logged.judge.borrow_mut() = Judge::default();
    // The turn that told the root it.
    let input = place(|kind| matches!(kind, Kind::Take(Take::Key { .. })));
    world.borrow_mut().enter(logged.thread, input);
    reading.hand(told());
    let kind = world.borrow().process().lines[take].kind.clone();
    let written = reader.main((logged.thread, take), &kind);
    assert!(written.is_empty() && reader.ended(), "{written:?}");
    assert_eq!(*logged.judge.borrow(), Judge::default());
}

/// An ask the root made before it took the registration thread's panic is
/// taken after that panic, live and replayed: the recording loads whole though
/// that thread's loop has no end, and the reader ends as it did live.
#[test]
fn an_ask_behind_the_registration_threads_panic_is_taken_in_the_replay() {
    use verbatim_recording::line::{Backtrace, PanicCatch};
    let (mut reader, logged) = started(|memory| {
        let recorder = memory.recorder;
        let register = memory.log().unwrap().lines.last().unwrap().n;
        let register = Stamped::made(Stamp::Line(register), ());
        recorder.input();
        let release = serde_json::json!({ "Release": [] });
        let release = recorder.send(Route::RootToRegistration, release);
        let registers = std::thread::Builder::new().name(threads::REGISTRATIONS.to_owned());
        let registers = registers.spawn(move || {
            recorder.take(register);
            recorder.panic(
                ("on purpose", "here"),
                PanicCatch::Caught {
                    edge: "a registration".to_owned(),
                },
                || Backtrace::NotCaptured,
                verbatim_recording::recorder::Waits::ForTheLock,
            );
            let told: Item<Element, FromListener> = Item::RegistrationPanicked;
            let told = recorder.send(Route::RegistrationToRoot, told);
            recorder.take(release);
            told
        });
        recorder.take(registers.unwrap().join().unwrap());
        let ending = Ending::Panicked(PanickedOn::Registration);
        recorder.line(&Kind::Over(shell::over(&ending, ReaderEnd::Panicked)));
        recorder.quits();
    });
    let turns: Vec<(ThreadNo, usize, Kind)> = {
        let world = logged.world.borrow();
        let process = world.process();
        let lines = process.lines.iter().enumerate();
        lines
            .filter(|(_, line)| matches!(line.kind, Kind::Take(_)))
            .map(|(place, line)| (process.thread_of(place).unwrap(), place, line.kind.clone()))
            .collect()
    };
    let [asks, first, second, told] = turns.as_slice() else {
        panic!("{turns:?}");
    };
    logged.world.borrow_mut().enter(asks.0, asks.1);
    let Reader::Listener(reading, _) = &mut reader else {
        unreachable!("a listener");
    };
    let start = reading.bench.before();
    let releases = vec![Effect::ReleaseOnRegistration(Vec::new())];
    let made = shell::make(&mut reading.bench, releases, &start, &mut Left::default());
    assert!(made.is_ok(), "{made:?}");
    for (thread, place, _) in [first, second] {
        reader.register((*thread, *place));
    }
    let written = reader.main((told.0, told.1), &told.2);
    assert!(written.is_empty() && reader.ended(), "{written:?}");
    let judge = logged.judge.borrow();
    assert_eq!(
        (judge.misses.as_slice(), judge.departures.as_slice()),
        ([].as_slice(), [].as_slice())
    );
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
            let sink = WinEventSink::new(std::sync::Arc::default(), |_, _| Ok(()));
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
    let main = opens(&process, *main.unwrap().0);
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = World::new(Rc::new(process), Rc::clone(&judge));
    let world = Rc::new(RefCell::new(world));
    let (reader, written) = Reader::start(
        &Start::Listener {
            windows_crash_dumps: false,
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

/// What the registration thread did as its loop ended follows from its root's
/// end, so where the root's replay stopped at a miss, that miss is the one
/// listed.
#[test]
fn a_roots_miss_is_the_only_one_though_its_registration_thread_ended() {
    let logged = world_started(|memory| {
        let recorder = memory.recorder;
        sets_hooks(recorder);
        let reads = move || {
            // A read of the clock that no root makes as it starts.
            recorder.clock(5);
            let _received = recorder.receive(to_child(1), "Core's message");
        };
        let ends = move || {
            let mut api = Recorded::new(Fake::default(), recorder);
            assert!(api.foreground().unwrap().is_some());
        };
        for (name, runs) in [
            (threads::MAIN, Box::new(reads) as Box<dyn FnOnce() + Send>),
            (threads::REGISTRATIONS, Box::new(ends)),
        ] {
            let thread = std::thread::Builder::new().name(name.to_owned());
            thread.spawn(runs).unwrap().join().unwrap();
        }
    });
    let (main, received) = {
        let world = logged.world.borrow();
        let process = world.process();
        let received = process
            .lines
            .iter()
            .position(|line| matches!(line.kind, Kind::Receive(_)));
        let main = process.named(threads::MAIN).unwrap();
        (opens(process, main), received.unwrap())
    };
    let start = Start::Listener {
        windows_crash_dumps: false,
        ignored: Vec::new(),
    };
    let (mut reader, _) =
        Reader::start(&start, TRACE.origin(), (&logged.world, false), main).unwrap();
    logged.judge.borrow_mut().misses.clear();
    reader.read((main.0, received), b"{}");
    reader.end_registrations();
    logged.world.borrow_mut().every_line_used();
    let misses = &logged.judge.borrow().misses;
    assert!(misses.is_empty(), "past the root's own: {misses:?}");
}

/// A listener's log with no event thread is of one that ended before it had
/// one: its root starts nothing, and what its main thread went on to is a miss.
#[test]
fn a_listener_with_no_event_thread_never_starts_its_root() {
    let logged = world_started(|memory| {
        let recorder = memory.recorder;
        let main = std::thread::Builder::new().name(threads::MAIN.to_owned());
        let reads = move || {
            let _received = recorder.receive(to_child(1), "Core's message");
        };
        main.spawn(reads).unwrap().join().unwrap();
    });
    let start = Start::Listener {
        windows_crash_dumps: false,
        ignored: Vec::new(),
    };
    let main = {
        let world = logged.world.borrow();
        opens(world.process(), world.named(threads::MAIN).unwrap())
    };
    let (reader, written) =
        Reader::start(&start, TRACE.origin(), (&logged.world, false), main).unwrap();
    assert!(written.is_empty() && reader.ended(), "{written:?}");
    logged.world.borrow_mut().every_line_used();
    let misses = &logged.judge.borrow().misses;
    assert!(
        matches!(misses.as_slice(), [only] if only.contains("Some(Receive")),
        "{misses:?}"
    );
}

/// Event handlers whose focus handler is called back on another thread, as UI
/// Automation does, before the call that adds it returns.
impl UiaEventApi for Fake {
    type Group = u32;
    type Handler = u32;
    type Focus = u32;
    type Sink = UiaSink<u32>;

    fn create_event_handler_group(&mut self) -> Result<Result<u32, i32>, Self::Miss> {
        panic!("no group is made")
    }

    fn add_handler(
        &mut self,
        _: &u32,
        _: &Handled,
        _: &u32,
        _: For,
        _: UiaSink<u32>,
    ) -> Result<Result<u32, i32>, Self::Miss> {
        panic!("no handler is added to a group")
    }

    fn add_event_handler_group(&mut self, _: &u32, _: &u32) -> Result<Result<(), i32>, Self::Miss> {
        panic!("no group is added")
    }

    fn remove_event_handler_group(
        &mut self,
        _: &u32,
        _: &u32,
    ) -> Result<Result<(), i32>, Self::Miss> {
        panic!("no group is removed")
    }

    fn add_focus_handler(
        &mut self,
        _: &u32,
        sink: UiaSink<u32>,
    ) -> Result<Result<u32, i32>, Self::Miss> {
        let called = std::thread::spawn(move || sink.deliver(UiaCallback::Focus { sender: 5 }));
        called.join().unwrap();
        Ok(Ok(1))
    }

    fn remove_focus_handler(&mut self, _: &u32) -> Result<Result<(), i32>, Self::Miss> {
        panic!("no focus handler is removed")
    }
}

/// A focus handler's registration unanswered at the log's end, with a callback
/// of its handler in a turn of its own on another thread, replays with nothing
/// missed: the callback goes to the handler's sink. So it does where a hook's
/// registration is unanswered on a second thread too, whose callback inside it
/// goes to the hook's.
#[test]
fn a_callback_on_another_thread_reaches_the_handler_of_an_open_registration() {
    for hook_too in [false, true] {
        let memory = Memory::start(LISTENER).unwrap();
        let recorder = memory.recorder;
        recorder.input();
        // The reader's one count of the events it hears.
        let numbers = std::sync::Arc::<EventNumbers>::default();
        let on = |name: &str, run: Box<dyn FnOnce() + Send>| {
            let thread = std::thread::Builder::new().name(name.to_owned());
            thread.spawn(run).unwrap().join().unwrap();
        };
        if hook_too {
            let numbers = std::sync::Arc::clone(&numbers);
            on(
                "hooks",
                Box::new(move || {
                    let mut api = Recorded::new(Fake::default(), recorder);
                    let sink = WinEventSink::new(numbers, |_, _| Ok(()));
                    super::starts::CALLS_BACK.set(true);
                    std::mem::forget(api.set_win_event_hook(0x8005, HookScope::AllProcesses, sink));
                }),
            );
        }
        on(
            threads::REGISTRATIONS,
            Box::new(move || {
                let mut api = Recorded::new(Fake::default(), recorder);
                // Any object it holds stands for the cache request.
                let request = api.open(&Pid::of::<7>()).unwrap().unwrap();
                let sink = UiaSink::new(numbers, |_, _| Ok(()));
                std::mem::forget(api.add_focus_handler(&request, sink));
                std::mem::forget(request);
            }),
        );
        // The process ends before either registration returns.
        let mut log = memory.log().unwrap();
        let registers = log.lines.iter().filter(|line| {
            matches!(&line.line.kind, Kind::Typed(typed) if matches!(typed.0, Call::Registration(_)))
        });
        let registers: Vec<NonZeroU64> = registers.map(|line| line.n).collect();
        assert_eq!(registers.len(), 1 + usize::from(hook_too));
        log.lines.retain(|line| {
            !matches!(&line.line.kind, Kind::Returned(returned) if registers.contains(&returned.call))
        });

        let process = Process::of(log);
        let place = |is: &dyn Fn(&Kind) -> bool| {
            let place = process
                .lines
                .iter()
                .position(|line| is(&line.kind))
                .unwrap();
            (process.thread_of(place).unwrap(), place)
        };
        let (main, _) = place(&|kind| matches!(kind, Kind::Process(_)));
        let main = opens(&process, main);
        let focused = place(&|kind| {
            matches!(kind, Kind::Delivered(delivered)
                if matches!(delivered.callback, Callback::Uia(_)))
        });
        let first = |name: &str| opens(&process, process.named(name).unwrap());
        let hooks = hook_too.then(|| first("hooks"));
        let registrations = first(threads::REGISTRATIONS);
        let judge = Rc::new(RefCell::new(Judge::default()));
        let world = World::new(Rc::new(process), Rc::clone(&judge));
        let world = Rc::new(RefCell::new(world));
        let start = Start::Listener {
            windows_crash_dumps: false,
            ignored: Vec::new(),
        };
        let (mut reader, _) = Reader::start(&start, TRACE.origin(), (&world, false), main).unwrap();
        *judge.borrow_mut() = Judge::default();

        let heard = Rc::new(RefCell::new(Vec::new()));
        let turns = Turns(Rc::clone(&world));
        if let Some((thread, first)) = hooks {
            world.borrow_mut().enter(thread, first);
            let heard = Rc::clone(&heard);
            let sink = WinEventSink::new(std::sync::Arc::default(), move |_, _| {
                heard.borrow_mut().push("the hook's");
                Ok(())
            });
            let mut api = Replayed::new(turns.clone());
            let set = api.set_win_event_hook(0x8005, HookScope::AllProcesses, sink);
            assert!(set.is_err(), "it never returned");
        }
        world.borrow_mut().enter(registrations.0, registrations.1);
        let mut api = Replayed::new(turns);
        let request = api.open(&Pid::of::<7>()).unwrap().unwrap();
        let into = Rc::clone(&heard);
        let sink = ReplayedSink::new(move |_, _| {
            into.borrow_mut().push("the handler's");
            Ok(())
        });
        assert!(api.add_focus_handler(&request, sink).is_err());
        reader.callback(focused);

        let judge = judge.borrow();
        assert_eq!(judge.misses, Vec::<String>::new(), "hook too: {hook_too}");
        assert_eq!(judge.departures, Vec::<String>::new());
        let expected = if hook_too {
            vec!["the hook's", "the handler's"]
        } else {
            vec!["the handler's"]
        };
        assert_eq!(*heard.borrow(), expected);
    }
}

/// A live hook's callbacks inside the hook thread's own call.
struct Hearing {
    traces: EventTraces,
    /// Where it reads each event through its API; none while that is in use,
    /// when each is dropped.
    reads: Option<&'static Recorder>,
}

impl Callbacks<Listened<Element>> for Hearing {
    type Api = Recorded<Fake>;

    fn traces(&self) -> &EventTraces {
        &self.traces
    }

    fn reading<T>(&self, read: impl FnOnce(&mut Self::Api) -> T) -> Result<T, Refusal> {
        let recorder = self.reads.ok_or(Refusal::InUse)?;
        Ok(read(&mut Recorded::new(Fake::default(), recorder)))
    }

    fn hand(&self, heard: Listened<Element>) {
        let recorder = self.reads.expect("an event read");
        let item: Item<Element, FromListener> = Item::Delivered(heard);
        drop(recorder.send(Route::CallbackToRoot, item));
    }
}

impl ClockApi for Fake {
    type Unread = Infallible;

    fn now(&mut self) -> Result<u64, Infallible> {
        Ok(5)
    }
}

impl HookCallbacks<Listened<Element>> for Hearing {
    fn received(&self, _: MsaaCallback) -> impl FnOnce(bool) {
        |_| {}
    }
}

/// An event that Windows delivers to a hook inside its thread's own call is
/// dropped live with nothing read, since the thread's one API is in use, and
/// its `refused` line has the replay do nothing for it either. Without that
/// line the replay reads what the log lacks, and with one for an event that was
/// read it leaves what was read unused: both are listed.
#[test]
fn an_event_a_hook_dropped_inside_a_call_is_dropped_in_the_replay() {
    let refused = |line: &Line| matches!(line.kind, Kind::Refused(_));
    for (drops, edited, listed) in [
        (true, false, false),
        (true, true, true),
        (false, false, false),
        (false, true, true),
    ] {
        let mut log = hooked_event(drops);
        let at = log.lines.iter().position(|line| refused(&line.line));
        assert_eq!(at.is_some(), drops, "{:?}", log.lines);
        match at {
            Some(at) if edited => drop(log.lines.remove(at)),
            None if edited => {
                let delivered = |line: &Line| matches!(line.kind, Kind::Delivered(_));
                let lines = log.lines.iter();
                let mut lines = lines.skip_while(|line| !delivered(&line.line)).skip(1);
                let read = lines.next().unwrap().n;
                let read = log.lines.iter().position(|line| line.n == read).unwrap();
                let mut line = log.lines[read].clone();
                line.line.kind = Kind::Refused(Refused {
                    why: Refusal::InUse,
                });
                log.lines.insert(read, line);
            }
            Some(_) | None => {}
        }
        let judge = replay_hook(log);
        let found = judge != Judge::default();
        assert_eq!(found, listed, "drops {drops}, edited {edited}: {judge:?}");
    }
}

/// The log of an event thread whose hook's set delivers one event inside
/// itself, dropped or read as `drops` says.
fn hooked_event(drops: bool) -> verbatim_recording::load::Log {
    let memory = Memory::start(LISTENER).unwrap();
    let recorder = memory.recorder;
    let live = std::thread::Builder::new().name(threads::EVENTS.to_owned());
    let live = live.spawn(move || {
        let traces = EventTraces::new(TRACE.origin());
        let numbers = traces.numbers();
        let hearing = Hearing {
            traces,
            reads: (!drops).then_some(recorder),
        };
        let sink = WinEventSink::new(numbers, move |callback, number| {
            callbacks::win_event(&hearing, callback, number)
        });
        super::starts::CALLS_BACK.set(true);
        let mut api = Recorded::new(Fake::default(), recorder);
        std::mem::forget(api.set_win_event_hook(0x8005, HookScope::AllProcesses, sink));
    });
    live.unwrap().join().unwrap();
    memory.log().unwrap()
}

/// What the replay lists of the event thread's one hook in `log`.
fn replay_hook(log: verbatim_recording::load::Log) -> Judge {
    let process = Process::of(log);
    let events = process.named(threads::EVENTS).unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = Rc::new(RefCell::new(World::new(
        Rc::new(process),
        Rc::clone(&judge),
    )));
    world.borrow_mut().from_start(events);
    let traces = Rc::new(EventTraces::new(TRACE.origin()));
    let handed = Handed::default();
    let sink = hook_sink(&world, &traces, &handed);
    let mut api = Replayed::new(Turns(Rc::clone(&world)));
    let hook = api.set_win_event_hook(0x8005, HookScope::AllProcesses, sink);
    assert!(hook.is_err() || hook.is_ok_and(|hook| hook.is_some()));
    world.borrow_mut().every_line_used();
    judge.take()
}

/// A defect the replayed root finds is a miss, though the recorded one found it
/// too, since the recording holds none: here the registration thread answered
/// twice.
#[test]
fn a_defect_of_the_roots_is_a_miss() {
    let answered = || -> Item<Element, FromListener> {
        Item::Answered(verbatim_reader_rules_rewrite::role::ListenerAnswer::Registered(Ok(())))
    };
    let (mut reader, logged) = started(|memory| {
        for _ in 0..2 {
            let recorder = memory.recorder;
            let told = move || recorder.send(Route::RegistrationToRoot, answered());
            recorder.take(std::thread::spawn(told).join().unwrap());
        }
    });
    *logged.judge.borrow_mut() = Judge::default();
    let world = &logged.world;
    let takes: Vec<(usize, Kind)> = {
        let world = world.borrow();
        let lines = world.process().lines.iter().enumerate();
        let takes = lines.filter(|(_, line)| matches!(line.kind, Kind::Take(_)));
        takes
            .map(|(place, line)| (place, line.kind.clone()))
            .collect()
    };
    let mut defects = Vec::new();
    for (place, kind) in takes {
        let _ = reader.main((logged.thread, place), &kind);
        let misses = &logged.judge.borrow().misses;
        let found = misses.iter().filter(|miss| miss.contains("a defect"));
        defects.push(found.count());
    }
    assert_eq!(defects, [0, 1], "{:?}", logged.judge.borrow().misses);
    let misses = &logged.judge.borrow().misses;
    let named = "a defect of the reader's: a second desktop registration";
    assert!(misses.iter().any(|miss| miss.contains(named)), "{misses:?}");
}

/// A worker's panic, which the recording says, is no defect the root found.
#[test]
fn a_workers_panic_is_no_defect_of_the_roots() {
    let (mut reader, logged) = started(|memory| memory.recorder.input());
    *logged.judge.borrow_mut() = Judge::default();
    let Reader::Listener(reading, _) = &mut reader else {
        unreachable!("a listener");
    };
    let made = |effect| {
        move |_: &mut _, bench: &mut Bench<_, _>, left: &mut _| {
            let start = bench.before();
            shell::make(bench, vec![effect], &start, left)
        }
    };
    let _ = reading.stepped(made(Effect::JobPanicked));
    assert_eq!(logged.judge.borrow().misses, Vec::<String>::new());
    let _ = reading.stepped(made(Effect::Defect(None, "another")));
    let misses = &logged.judge.borrow().misses;
    assert!(
        matches!(misses.as_slice(), [miss] if miss.contains("a defect of the reader's: another")),
        "{misses:?}"
    );
}
