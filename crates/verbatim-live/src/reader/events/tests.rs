//! The callbacks' and the registration thread's tests: whose trace each line
//! shows, a registration item's panic, and where an element may be released.

use std::cell::RefCell;
use std::rc::Rc;

use verbatim_reader_rules_rewrite::event::Listened;

use verbatim_windows_calls::api::{MsaaCallback, Recorded, UiaApi as _, WindowsApi};

use verbatim_log::{self as log, Category};
use verbatim_model::TraceId;
use verbatim_model::objects::{FollowGroup, objid};
use verbatim_protocol::peer::FromOutpost;
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_reader_rules_rewrite::registration::{FollowHeard, Following, Registrar};
use verbatim_recording::recorder::{Carrier, carrier, unrecorded};
use verbatim_test_log::{Line, logged};
use verbatim_win32::threads::{MayBlock, Mta};

use windows::Win32::UI::WindowsAndMessaging::{EVENT_OBJECT_FOCUS, EVENT_OBJECT_LOCATIONCHANGE};

use super::{Asked, Hearing, forbid_com, take, win_event_sink};
use crate::System;
use crate::reader::platform::Element;

/// Callbacks of a reader's, which hand what they hear nowhere.
fn hearing() -> Hearing<FollowHeard<Element>> {
    Hearing::new(std::sync::Arc::new(|_| {}), TRACE.origin(), unrecorded())
}

/// The trace each of `lines` shows.
fn traces(lines: &[Line]) -> Vec<Option<TraceId>> {
    lines.iter().map(|line| line.trace).collect()
}

/// What the callback of an event says of dropping it shows the event's
/// own trace, the next event's another.
#[test]
fn a_dropped_events_line_shows_the_events_trace() {
    let hearing = hearing();
    let (begun, lines) = logged(|| {
        let numbers = hearing.numbers();
        [1, 2].map(|event| {
            hearing.event(numbers.next(), |trace| {
                log::handled!(Category::Uia, event, "an event is dropped");
                trace
            })
        })
    });
    assert_eq!(begun[0], TRACE);
    assert_ne!(begun[0], begun[1]);
    assert_eq!(traces(&lines), begun.map(Some));
}

/// Each `WinEvent` writes one line under its own trace, the one the
/// listener's filter drops too: here a move of the desktop window's
/// client, which it drops, then a focus on it, which it keeps.
#[test]
fn each_win_event_kept_or_dropped_writes_one_line_under_its_trace() {
    let (handed, kept) = std::sync::mpsc::channel();
    let hearing: Hearing<Listened<Element>> = Hearing::new(
        std::sync::Arc::new(move |heard| {
            if let Listened::WinEvent(tell) = heard {
                let _ = handed.send(tell.trace);
            }
        }),
        TRACE.origin(),
        unrecorded(),
    );
    let Ok(desktop) = WindowsApi::desktop(&mut System);
    let desktop = desktop.expect("the desktop window");
    let window = isize::try_from(desktop.get()).expect("a handle");
    let api = Rc::new(RefCell::new(Recorded::new(System, unrecorded())));
    let sink = win_event_sink(&api, &hearing);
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
        let live = crate::Live::new(mta, crate::Charge::Unleased).expect("a client");
        let mut api = Recorded::new(live, unrecorded());
        let following = Following {
            number: request(1),
            elements: Vec::new(),
            group: FollowGroup::Base,
            trace: TRACE,
        };
        let ((), lines) = logged(|| {
            take::<FromOutpost>(
                &mut Registrar::default(),
                &mut api,
                may_block,
                &hearing(),
                &|_| log::info!(Category::Uia, "registered"),
                Asked::Register(following),
            );
        });
        crate::reader::platform::end_api(api).leave();
        lines
    })
    .expect("a thread")
    .join()
    .expect("the registering thread");
    assert_eq!(traces(&lines), [Some(TRACE)]);
}

/// A panic in an item of the registration thread's tells the main
/// thread once; from then on the registrar makes only releases, a
/// registration asked after is dropped unanswered, and its end keeps
/// what it registered.
#[test]
fn a_registration_items_panic_tells_the_main_thread_and_only_releases_follow() {
    use std::sync::mpsc;

    use verbatim_reader_rules_rewrite::platform::{ReadsBy, Runs, UnopenedElement, Windows as _};
    use verbatim_recording::ids::{LogId, ReaderRole};
    use verbatim_recording::line::Kind;
    use verbatim_recording::memory::Memory;

    use super::Registering;
    use crate::reader::platform::{WinApis, end, worker};

    let memory = Memory::start(LogId::Reader {
        role: ReaderRole::Outpost,
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
        peer: std::num::NonZeroU64::MIN,
    })
    .expect("the test's recorder");
    let memory: &'static Memory = Box::leak(Box::new(memory));
    let recorder = memory.recorder;
    let release_lines = || {
        let log = memory.log().expect("the log");
        let lines = log.lines.into_iter().map(|numbered| numbered.line);
        lines
            .filter(|line| matches!(line.kind, Kind::Release(_)))
            .count()
    };
    let (answered, released, fault) = std::thread::spawn(move || {
        let mta = Mta::join().expect("the apartment");
        let hearing = Hearing::<FollowHeard<Element>>::new(
            std::sync::Arc::new(|_| {}),
            TRACE.origin(),
            recorder,
        );
        let (answer, answers) = mpsc::channel();
        let (told, panics) = mpsc::channel();
        let registering = Registering::<FromOutpost>::start(
            &hearing,
            move |made, _| {
                let _ = answer.send(made);
            },
            // Told inside the item, on the registration thread.
            move |_| {
                let held = super::LiveTurns::of_thread(System, Carrier::of(recorder)).is_err();
                let _ = told.send(held);
            },
        )
        .expect("the registration thread");
        let id = registering.id;
        let by = Carrier::<carrier::Inbox>::of(recorder);
        let fault = verbatim_faults::arm(
            verbatim_faults::Fault::RegistrationItemPanics,
            move |of: &u64| *of == id,
            1,
        );
        registering.unregister(request(1), &by);
        // Bounded only so that a thread that unwound, which never tells,
        // fails the test rather than hanging it.
        let held = panics
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the main thread is told");
        assert!(held, "the thread holds its own turns");
        registering.register(
            Following {
                number: request(2),
                elements: Vec::new(),
                group: FollowGroup::Base,
                trace: TRACE,
            },
            &by,
        );
        let (lease, leased) = crate::Lease::new();
        let joined = Mta::join().expect("the apartment");
        let mut platform =
            worker(joined, Runs::Outpost(ReadsBy::Calls), leased, recorder).expect("a client");
        let desktop = platform
            .desktop()
            .expect("a live read misses nothing")
            .expect("the desktop's window");
        let element = platform
            .window_element(desktop, &[])
            .expect("the desktop's element");
        let before = release_lines();
        registering.release(vec![UnopenedElement::of::<WinApis>(element)], &by);
        registering.end();
        let released = release_lines() - before;
        end(platform).leave();
        drop(lease);
        drop(hearing);
        mta.leave();
        (answers.try_recv().ok(), released, fault)
    })
    .join()
    .expect("the test's thread");
    assert!(answered.is_none(), "{answered:?}");
    assert_eq!(released, 1, "the release asked after the panic is made");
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
            Registering::<FromOutpost>::start(
                &hearing,
                |_, _| {},
                |_| panic!("no registration item panics here"),
            )
            .expect("the registration thread")
        });
        first.unregister(request(1), &Carrier::<carrier::Inbox>::of(recorders[0]));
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
        let live = crate::Live::new(mta, crate::Charge::Unleased).expect("a client");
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
