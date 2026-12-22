//! A reader's start and its registration thread in the replay: what the
//! recording holds that the replayed root did not ask, and hooks Windows
//! refused.

use super::*;
use std::convert::Infallible;
use verbatim_windows_calls::api::route::Route;

use verbatim_reader_rules_rewrite::bench::Handed;
use verbatim_reader_rules_rewrite::callbacks::{self, Callbacks, HookCallbacks};
use verbatim_reader_rules_rewrite::event::Listened;
use verbatim_recording::recorder::Recorder;
use verbatim_recording::threads;
use verbatim_windows_calls::api::{
    Call, Callback, ClockApi, EventNumbers, Handled, HookScope, MsaaCallback, Replayed,
    ReplayedSink, Route as For, UiaCallback, UiaEventApi, UiaSink, WinEventApi, WinEventSink,
};

use crate::reader::hooks::hook_sink;
use crate::world::tests::Fake;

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
    let Reader::Listener(reading, _) = &mut reader else {
        unreachable!("a listener");
    };
    *logged.judge.borrow_mut() = Judge::default();
    // The turn that told the root it.
    let input = place(|kind| matches!(kind, Kind::Take(Take::Pass { .. })));
    world.borrow_mut().enter(logged.thread, input);
    reading.hand(told());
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
    let world = World::new(Rc::new(process), Rc::clone(&judge));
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
                    let sink = WinEventSink::new(numbers, |_, _| {});
                    std::mem::forget(api.set_win_event_hook(0x8005, HookScope::AllProcesses, sink));
                    super::starts::called_back_here();
                }),
            );
        }
        on(
            threads::REGISTRATIONS,
            Box::new(move || {
                let mut api = Recorded::new(Fake::default(), recorder);
                // Any object it holds stands for the cache request.
                let request = api.open(&Pid::of::<7>()).unwrap().unwrap();
                let sink = UiaSink::new(numbers, |_, _| {});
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
        let main = place(&|kind| matches!(kind, Kind::Process(_)));
        let focused = place(&|kind| {
            matches!(kind, Kind::Delivered(delivered)
                if matches!(delivered.callback, Callback::Uia(_)))
        });
        let first = |name: &str| {
            let thread = process.named(name).unwrap();
            (thread, process.threads[&thread].lines[0])
        };
        let hooks = hook_too.then(|| first("hooks"));
        let registrations = first(threads::REGISTRATIONS);
        let judge = Rc::new(RefCell::new(Judge::default()));
        let world = World::new(Rc::new(process), Rc::clone(&judge));
        let world = Rc::new(RefCell::new(world));
        let start = Start::Listener {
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
            });
            let mut api = Replayed::new(turns.clone());
            let set = api.set_win_event_hook(0x8005, HookScope::AllProcesses, sink);
            assert!(set.is_err(), "it never returned");
        }
        world.borrow_mut().enter(registrations.0, registrations.1);
        let mut api = Replayed::new(turns);
        let request = api.open(&Pid::of::<7>()).unwrap().unwrap();
        let into = Rc::clone(&heard);
        let sink = ReplayedSink::new(move |_, _| into.borrow_mut().push("the handler's"));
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

/// A live hook's callbacks, over the recording's API.
struct Hearing {
    traces: EventTraces,
    recorder: &'static Recorder,
}

impl Callbacks<Listened<Element>> for Hearing {
    type Api = Recorded<Fake>;

    fn traces(&self) -> &EventTraces {
        &self.traces
    }

    fn reading<T>(&self, read: impl FnOnce(&mut Self::Api) -> T) -> Option<T> {
        Some(read(&mut Recorded::new(Fake::default(), self.recorder)))
    }

    fn hand(&self, heard: Listened<Element>) {
        let heard: Item<Element, FromListener> = Item::Delivered(heard);
        let _ = self.recorder.send(Route::CallbackToRoot, heard);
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

/// What a hook hears inside a call is its root's as that call returns, by the
/// recorded `send` the live callback wrote inside it, with nothing more run.
#[test]
fn what_a_hook_hears_inside_a_call_is_its_roots_as_the_call_returns() {
    let memory = Memory::start(LISTENER).unwrap();
    let recorder = memory.recorder;
    let live = std::thread::Builder::new().name(threads::EVENTS.to_owned());
    let live = live.spawn(move || {
        let traces = EventTraces::new(TRACE.origin());
        let numbers = traces.numbers();
        let hearing = Hearing { traces, recorder };
        let sink = WinEventSink::new(numbers, move |callback, number| {
            callbacks::win_event(&hearing, callback, number);
        });
        super::starts::CALLS_BACK.set(true);
        let mut api = Recorded::new(Fake::default(), recorder);
        std::mem::forget(api.set_win_event_hook(0x8005, HookScope::AllProcesses, sink));
    });
    live.unwrap().join().unwrap();
    let process = Process::of(memory.log().unwrap());
    let events = process.named(threads::EVENTS).unwrap();
    let sent = process.lines.iter().zip(&process.numbers);
    let mut sent = sent.filter(|(line, _)| matches!(line.kind, Kind::Send(_)));
    let sent = NonZeroU64::new(*sent.next().expect("the callback handed it on").1).unwrap();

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
    assert!(hook.unwrap().is_some());
    let given = handed.take(sent).expect("the root's, by its line");
    assert!(matches!(
        given.item(),
        Item::Delivered(Listened::WinEvent(_))
    ));
    assert_eq!(*judge.borrow(), Judge::default());
}
