//! The callbacks' and the registration thread's tests: whose trace each line
//! shows, a registration item's panic, and where an element may be released.

use std::cell::RefCell;
use std::rc::Rc;

use verbatim_model::objects::{ElementKey, RuntimeId};
use verbatim_reader_rules::heard::Listened;
use verbatim_reader_rules::platform::UnopenedElement;
use verbatim_reader_rules::run::{Followed, FollowedElement};

use verbatim_windows_calls::api::{MsaaCallback, Recorded, UiaApi as _, UiaCallback, WindowsApi};

use verbatim_log::{self as log, Category};
use verbatim_model::objects::{FollowGroup, objid};
use verbatim_model::{TraceId, WindowHandle};
use verbatim_protocol::peer::fixtures::{TRACE, request, rules};
use verbatim_protocol::peer::{EventKind, FromListener, FromOutpost};
use verbatim_reader_rules::registration::{Asked, Follow, FollowHeard, Following, Registrar};
use verbatim_reader_rules::shell::Item;
use verbatim_recording::recorder::testing::by;
use verbatim_recording::recorder::{Carrier, carrier, unrecorded};
use verbatim_rule_types::ListenerRules;
use verbatim_test_log::{Line, logged};
use verbatim_win32::threads::{MayBlock, Mta, Sta};

use windows::Win32::UI::WindowsAndMessaging::{EVENT_OBJECT_FOCUS, EVENT_OBJECT_LOCATIONCHANGE};

use super::{
    Contained, Hearing, HookRefusals, Hooks, NotTaken, Refusing, Serving, forbid_com, sink,
    win_event_sink,
};
use crate::HookCalls;
use crate::reader::platform::{Element, WinApis};
use verbatim_win32::system::{System, system_turns};

/// Callbacks of a reader's, which hand what they hear nowhere.
fn hearing() -> Hearing<FollowHeard<Element>> {
    Hearing::new(std::sync::Arc::new(|_| {}), TRACE.origin(), unrecorded())
}

/// The trace each of `lines` shows.
fn traces(lines: &[Line]) -> Vec<Option<TraceId>> {
    lines.iter().map(|line| line.trace).collect()
}

/// What a UI Automation callback says of dropping its event shows the
/// event's own trace, the next event's another.
#[test]
fn a_dropped_events_line_shows_the_events_trace() {
    let lines = MayBlock::spawn("calling back".to_owned(), |_| {
        let mta = Mta::join().expect("the apartment");
        let live = crate::Live::new(crate::Charge::Unleased(mta)).expect("a client");
        let mut api = Recorded::new(live, unrecorded());
        let cache = api.cache_request(&Vec::new()).unwrap().unwrap();
        let sender = api.root_element(&cache).unwrap().expect("the root");
        drop(cache);
        let follow = Follow(request(1), WindowHandle::of::<1>());
        let sink = sink(&hearing(), follow, EventKind::UiaTextChanged);
        let ((), lines) = logged(|| {
            // Its cache holds no property, so it is not heard.
            for _ in 0..2 {
                sink.deliver(UiaCallback::Event {
                    sender: sender.clone(),
                    event: verbatim_windows_calls::api::uia::numbers::event::TEXT_CHANGED,
                });
            }
        });
        drop(sender);
        crate::reader::platform::end_api(api).leave();
        lines
    })
    .expect("a thread")
    .join()
    .expect("the calling thread");
    let traces = traces(&lines);
    let (first, last) = (traces[0], traces[traces.len() - 1]);
    assert_eq!(first, Some(TRACE));
    assert!(last.is_some() && last != first, "{lines:?}");
}

/// What the hook thread judges by, given the rules `rules`.
fn refusing(rules: &ListenerRules) -> Rc<Refusing> {
    Rc::new(Refusing::new(HookRefusals::of(rules)))
}

/// Refusals sent to an idle hook thread are taken with no event of theirs arriving, and
/// the root is handed their generation.
#[test]
fn an_idle_hook_thread_takes_the_refusals_it_is_sent() {
    let (handed, heard) = std::sync::mpsc::channel();
    let hand = move |heard| {
        let _ = handed.send(heard);
    };
    let hearing: Hearing<Listened<Element>> =
        Hearing::new(std::sync::Arc::new(hand), TRACE.origin(), unrecorded());
    let refusals = HookRefusals::of(&rules());
    let hooks = Hooks::start(refusals.clone(), &hearing).expect("the hooks");
    assert_eq!(hooks.change(refusals.clone(), &by()), Ok(()));
    // The desktop's own events may come first.
    let limit = std::time::Duration::from_secs(10);
    let taken = loop {
        if let Listened::RefusalsTaken(taken) = heard.recv_timeout(limit).expect("its word") {
            break taken;
        }
    };
    assert_eq!(taken, refusals.generation());
}

/// Refusals sent to a hook thread that has ended are refused, which its shell ends the
/// reader for.
#[test]
fn a_hook_thread_that_ended_takes_no_refusals() {
    let (sends, _) = std::sync::mpsc::channel();
    let hooks = Hooks {
        refusals: sends,
        thread: None,
    };
    let sent = hooks.change(HookRefusals::of(&rules()), &by());
    assert_eq!(sent, Err(NotTaken::Ended));
}

/// Each `WinEvent` writes one line under its own trace, the one the
/// listener's filter drops too: here a move of the desktop window's
/// client, which it drops, then a focus on it, which it keeps.
#[test]
fn each_win_event_kept_or_dropped_writes_one_line_under_its_trace() {
    let (handed, kept) = std::sync::mpsc::channel();
    let hearing: Hearing<Listened<Element>> = Hearing::new(
        std::sync::Arc::new(move |heard| {
            if let Listened::WinEvent(hooked) = heard {
                let _ = handed.send(hooked.stamp.trace);
            }
        }),
        TRACE.origin(),
        unrecorded(),
    );
    let Ok(desktop) = WindowsApi::desktop(&mut System);
    let desktop = desktop.expect("the desktop window");
    let window = isize::try_from(desktop.get()).expect("a handle");
    let api = Rc::new(RefCell::new(Recorded::new(HookCalls, unrecorded())));
    let sink = win_event_sink(&api, &refusing(&rules()), &hearing);
    let ((), lines) = logged(|| {
        for event in [EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_FOCUS] {
            sink.deliver(MsaaCallback::WinEvent {
                event,
                window,
                object: objid::CLIENT,
                child: 7,
                thread: 0,
                time: 0,
            });
        }
    });
    let said: Vec<_> = (lines.iter())
        .map(|line| {
            let kept = line.fields.iter().find(|(name, _)| *name == "kept");
            (line.message.as_str(), kept.map(|(_, kept)| kept.as_str()))
        })
        .collect();
    let received = "WinEvent received";
    assert_eq!(said, [(received, Some("false")), (received, Some("true"))]);
    let handed: Vec<_> = kept.try_iter().map(Some).collect();
    let traces = traces(&lines);
    assert_eq!(traces[0], Some(TRACE));
    assert_ne!(traces[0], traces[1]);
    assert_eq!(traces[1..], handed);
}

/// What is written while a follow is registered shows the trace it was
/// asked for.
#[test]
fn a_registrations_lines_show_the_trace_that_asked() {
    let lines = MayBlock::spawn("registering".to_owned(), |may_block| {
        let mta = Mta::join().expect("the apartment");
        let live = crate::Live::new(crate::Charge::Unleased(mta)).expect("a client");
        let mut api = Recorded::new(live, unrecorded());
        let cache = api.cache_request(&Vec::new()).unwrap().unwrap();
        let focused = api.focused(&cache).unwrap().expect("the focused element");
        let key = api.runtime_id(&focused).unwrap().expect("its runtime id");
        let key = ElementKey::of(RuntimeId(key)).expect("a key");
        drop((cache, focused));
        let Ok(window) = WindowsApi::desktop(&mut System);
        let following = Following {
            number: request(1),
            followed: Some(Followed {
                focus: FollowedElement {
                    key,
                    window: window.expect("the desktop window"),
                },
                parent: None,
            }),
            group: FollowGroup::Base,
            trace: TRACE,
        };
        let hearing = hearing();
        let mut serving = Serving::new(Registrar::default(), api);
        let (told, lines) = logged(|| {
            let sink = |of, kind| {
                log::info!(Category::Uia, ?kind, "a handler is made");
                sink(&hearing, of, kind)
            };
            let asked = Asked::register(following);
            serving.take::<FromOutpost>(asked, may_block, sink, Contained { id: 0 })
        });
        assert!(matches!(told, Some(Item::Answered(_))), "{told:?}");
        let api = serving.end().expect("no item panicked");
        crate::reader::platform::end_api(api).leave();
        lines
    })
    .expect("a thread")
    .join()
    .expect("the registering thread");
    assert!(!lines.is_empty(), "a line for each handler");
    assert!(
        traces(&lines).iter().all(|trace| *trace == Some(TRACE)),
        "{lines:?}"
    );
}

/// A panic in an item of the registration thread's tells the main
/// thread once; from then on the registrar makes only releases, a
/// registration asked after is dropped unanswered, and its end removes
/// nothing of what it registered before, whose state is not trusted.
#[test]
fn a_registration_items_panic_tells_the_main_thread_and_only_releases_follow() {
    use std::sync::mpsc;

    use verbatim_reader_rules::platform::{ReadsBy, Runs};
    use verbatim_reader_rules::role::ListenerAnswer;
    use verbatim_recording::ids::{LogId, ReaderRole};
    use verbatim_recording::line::Kind;
    use verbatim_recording::memory::Memory;
    use verbatim_window_facts::Windows as _;

    use super::Registering;
    use crate::reader::platform::{end, worker};

    let memory = Memory::start(LogId::Reader {
        role: ReaderRole::Listener,
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
        peer: std::num::NonZeroU64::MIN,
    })
    .expect("the test's recorder");
    let memory: &'static Memory = Box::leak(Box::new(memory));
    let recorder = memory.recorder;
    let lines = || memory.log().expect("the log").lines;
    let (answered, before, fault) = std::thread::spawn(move || {
        let sta = Sta::join().expect("the apartment");
        let hearing = Hearing::<Listened<Element>>::new(
            std::sync::Arc::new(|_| {}),
            TRACE.origin(),
            recorder,
        );
        let (answer, answers) = mpsc::channel();
        let (told, panics) = mpsc::channel();
        let registering = Registering::<FromListener>::start(
            &hearing,
            // Told in the item's turn, on the registration thread.
            move |item, _| match item {
                Item::RegistrationPanicked => {
                    let held = system_turns(Carrier::of(recorder)).is_err();
                    let _ = told.send(held);
                }
                item @ (Item::Completed(..)
                | Item::Panicked(_)
                | Item::Unstarted(..)
                | Item::Answered(_)
                | Item::Delivered(_)
                | Item::RecordingBegun) => {
                    let _ = answer.send(item);
                }
            },
        )
        .expect("the registration thread");
        let by = Carrier::<carrier::Inbox>::of(recorder);
        // Bounded, as each wait here, only so that a thread that never tells fails
        // the test rather than hanging it.
        let limit = std::time::Duration::from_secs(10);
        registering.ask(Asked::register(()), &by);
        let registered = answers.recv_timeout(limit).expect("its answer");
        assert!(
            matches!(
                registered,
                Item::Answered(ListenerAnswer::Registered(Ok(())))
            ),
            "{registered:?}"
        );
        let id = registering.id;
        let fault = verbatim_faults::arm(
            verbatim_faults::Fault::RegistrationItemPanics,
            move |of: &u64| *of == id,
            1,
        );
        registering.ask(Asked::unregister(request(1)), &by);
        let held = panics.recv_timeout(limit).expect("the main thread is told");
        // The panicking item's `take` is written before it tells, and is the
        // registration thread's last line until the next ask.
        let before = lines().len();
        assert!(held, "the thread holds its own turns");
        registering.ask(Asked::register(()), &by);
        let (lease, leased) = crate::Lease::new();
        let joined = Sta::join().expect("the apartment");
        let mut platform =
            worker(joined, Runs::Outpost(ReadsBy::Calls), leased, recorder).expect("a client");
        let desktop = platform
            .desktop()
            .expect("a live read misses nothing")
            .expect("the desktop's window");
        let element = platform
            .connecting()
            .expect("an outpost\'s")
            .window_element(desktop, &[])
            .expect("the desktop's element");
        registering.ask(
            Asked::release(vec![UnopenedElement::of::<WinApis>(element)]),
            &by,
        );
        registering.end();
        end(platform).leave();
        drop(lease);
        drop(hearing);
        sta.leave();
        (answers.try_recv().ok(), before, fault)
    })
    .join()
    .expect("the test's thread");
    assert!(answered.is_none(), "{answered:?}");
    // An event told meanwhile is another thread's, and only the registration
    // thread takes.
    let lines: Vec<_> = lines().into_iter().map(|line| line.line).collect();
    let mut taken = lines.iter().rev();
    let take = taken.find(|line| matches!(line.kind, Kind::Take(_)));
    let thread = take.expect("the release is taken").th;
    let own = lines[before..].iter().filter(|line| line.th == thread);
    let own: Vec<_> = own.map(|line| line.kind.name()).collect();
    assert_eq!(
        own,
        ["take", "take", "release", "released", "over"],
        "the registration asked after the panic is taken and not made, the \
         release is made, and nothing is removed"
    );
    drop(fault);
}

/// An item is taken in the log of the reader that asked it, though another
/// reader of the process started after that reader and before the ask.
#[test]
fn an_item_is_taken_in_its_own_readers_log_after_another_reader_starts() {
    use verbatim_recording::ids::{LogId, ReaderRole};
    use verbatim_recording::memory::Memory;

    use super::Registering;

    let logs = [1, 2].map(|generation| {
        Memory::start(LogId::Reader {
            role: ReaderRole::Outpost,
            pid: std::num::NonZeroU32::MIN,
            generation: std::num::NonZeroU32::new(generation).expect("a generation"),
            peer: std::num::NonZeroU64::MIN,
        })
        .expect("the test's recorder")
    });
    let recorders = logs.each_ref().map(|memory| memory.recorder);
    std::thread::spawn(move || {
        let mta = Mta::join().expect("the apartment");
        let [first, second] = recorders.map(|recorder| {
            let hearing = Hearing::<FollowHeard<Element>>::new(
                std::sync::Arc::new(|_| {}),
                TRACE.origin(),
                recorder,
            );
            Registering::<FromOutpost>::start(&hearing, |item, _| {
                panic!("a removal tells nothing: {item:?}")
            })
            .expect("the registration thread")
        });
        let by = Carrier::<carrier::Inbox>::of(recorders[0]);
        first.ask(Asked::unregister(request(1)), &by);
        // Each end waits for what was asked before it.
        first.end();
        second.end();
        mta.leave();
    })
    .join()
    .expect("the test's thread");
    let taken = logs.map(|memory| {
        let written = memory.written().expect("the lines");
        let takes = written.iter().filter(|(kind, _)| *kind == "take");
        takes.count()
    });
    assert_eq!(taken, [1, 0], "the first reader's item, in its own log");
}

/// The environment variable that makes the test below its own child.
const RELEASING: &str = "VERBATIM_TEST_RELEASE_ON_A_REFUSING_THREAD";

/// An element released on a thread marked to release no COM object, as
/// a reader's main thread is, ends the process in a debug build, with
/// why on standard error; the same release on the thread before it is
/// marked does not. The test runs itself as its
/// child, which makes the release.
#[test]
fn an_element_released_on_a_refusing_thread_ends_the_process() {
    if std::env::var_os(RELEASING).is_some() {
        let mta = verbatim_win32::threads::Mta::join().expect("the apartment");
        let live = crate::Live::new(crate::Charge::Unleased(mta)).expect("a client");
        let mut api = Recorded::new(live, verbatim_recording::recorder::unrecorded());
        let request = api.cache_request(&Vec::new()).unwrap().unwrap();
        let first = api
            .root_element(&request)
            .unwrap()
            .expect("the desktop's root");
        drop(request);
        let second = first.clone();
        drop(first);
        forbid_com();
        drop(second);
        println!("the release was let through");
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().expect("this test binary"))
        .args([
            "--exact",
            "reader::events::tests::an_element_released_on_a_refusing_thread_ends_the_process",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(RELEASING, "1")
        .output()
        .expect("the child ran");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if cfg!(debug_assertions) {
        // `std::process::abort` ends the process by a fast fail.
        assert_eq!(
            output.status.code(),
            Some(0xC000_0409_u32.cast_signed()),
            "{stdout}{stderr}"
        );
        assert!(
            stderr.lines().any(|line| line
                == "a COM object was released on the thread \"reader::events::tests::an_element_released_on_a_refusing_thread_ends_the_process\", which must stay responsive"),
            "{stderr}"
        );
        assert!(!stdout.contains("the release was let through"), "{stdout}");
    } else {
        assert!(output.status.success(), "{stdout}{stderr}");
    }
}
