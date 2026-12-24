//! How a registration and a read through UI Automation end when the
//! application has closed or never answers: each is answered, a held one at
//! the time limit the process set for it (`verbatim_uia::UIA_CONNECTION_TIMEOUT`,
//! `verbatim_uia::UIA_TRANSACTION_TIMEOUT`), while mockapp still holds the call.
//!
//! The limits are settings of the process, and nextest gives each test one of
//! its own.

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::fixtures::request;
use verbatim_reader_rules_rewrite::platform::{Access, Call, CallError};
use verbatim_reader_rules_rewrite::role::FollowRegistered;
use verbatim_reader_rules_rewrite::values::uia;
use verbatim_uia::{
    Part, PropertyEvent, Registration, Scope, Subscription, UIA_CONNECTION_TIMEOUT, Uia,
};
use verbatim_windows_calls::failure::AppFailure;
use windows::Win32::UI::Accessibility::{IUIAutomation2, UIA_NamePropertyId};
use windows::core::{AgileReference, Interface as _};

use crate::common::{
    Api, Child, FOLLOW, MockApp, Reader, WAIT, follow, follow_as, node_of, on_platform, reached,
};

/// The number of the follow made after the held one.
const NEXT: u64 = FOLLOW + 1;

/// The transaction timeout the held read's test sets: the product's own, 10
/// seconds, is as long as a test may take. Shorter than the connection
/// timeout, so that the two are told apart.
const SHORT: Duration = Duration::from_secs(1);

/// How long at least UI Automation reports a registration on an element as
/// made after looking the element up, though its application has ended since:
/// it did for 495 to 506 milliseconds on both of GitHub's runners (2026-12-24),
/// however the application ended and whether or not the element was read in
/// between. A little less here, for its clock's own step.
const TRUSTED: Duration = Duration::from_millis(400);

/// How an application ends.
#[derive(Clone, Copy)]
enum Ends {
    /// It closes its window and leaves, as one its user closes does.
    Closed,
    /// Its process is ended, as by a crash or Task Manager.
    Killed,
}

impl Ends {
    /// Ends `app`; its process has ended once this returns.
    fn end(self, app: MockApp) {
        match self {
            Self::Closed => app.quit(),
            Self::Killed => drop(app),
        }
    }
}

/// Makes registration after registration, by `register`, on an element that was
/// looked up after `before` and whose application has ended since. Each is
/// answered without waiting out a timeout: as made while UI Automation still
/// takes the element for there ([`TRUSTED`]), then as on an object that is
/// gone.
fn answered_made_then_gone(before: Instant, mut register: impl FnMut() -> Call<()>) {
    let started = Instant::now();
    let mut made = 0_u32;
    loop {
        let asked = Instant::now();
        let answer = register();
        let took = asked.elapsed();
        assert!(took < UIA_CONNECTION_TIMEOUT, "answered after {took:?}");
        match answer {
            Ok(()) => made += 1,
            Err(CallError::Gone(_)) => break,
            Err(error) => panic!("answered {error:?}"),
        }
        assert!(started.elapsed() < WAIT, "made {made} times, never gone");
    }
    let since = before.elapsed();
    println!("RESULT made {made} times, gone {since:?} after the lookup");
    assert!(since >= TRUSTED, "gone {since:?} after the lookup");
}

/// A follow of a node whose application has ended since its job found it is
/// answered at once by the registration thread, which then makes the next, in
/// another application: [`answered_made_then_gone`] says with what.
fn a_follow_on_an_ended_application_is_answered(ends: Ends) {
    let next = MockApp::start(Api::Uia);
    let app = MockApp::start_beside(&next);
    let mut reader = Reader::new();
    let (other, mut kept_too) = reached(&next, Child::Notes, |steps| reader.keep(steps));
    let (other, _) = node_of(&mut |steps| reader.keep(steps), &other);
    let opened_next = reader.run(follow_as(&other, NEXT));
    let before = Instant::now();
    let (notes, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let (notes, _) = node_of(&mut |steps| reader.keep(steps), &notes);
    ends.end(app);
    answered_made_then_gone(before, || {
        // Finding what to register on is no call into the application.
        let opened = reader.run(follow(&notes));
        let answer = reader.register(opened);
        reader.unregister(request(FOLLOW));
        assert_eq!(answer.number, request(FOLLOW));
        answer.made
    });
    let made = reader.register(opened_next);
    reader.unregister(request(NEXT));
    reader.release_all(&mut [&mut kept, &mut kept_too]);
    assert_eq!(
        made,
        FollowRegistered {
            number: request(NEXT),
            made: Ok(())
        }
    );
}

#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_registration_on_an_application_that_closed_is_answered() {
    a_follow_on_an_ended_application_is_answered(Ends::Closed);
}

#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_registration_on_an_application_that_was_killed_is_answered() {
    a_follow_on_an_ended_application_is_answered(Ends::Killed);
}

/// A registration of verbatim-uia's own, as the event recorder makes one, over
/// the subtree of a window whose application has ended since the window's
/// lookup is answered at once: [`answered_made_then_gone`] says with what.
fn a_registration_over_an_ended_applications_window_is_answered(ends: Ends) {
    let app = MockApp::start(Api::Uia);
    let client = Uia::new().expect("a client");
    let before = Instant::now();
    let window = client.window_live(isize::from(app.window()));
    let window = window.expect("mockapp's window's element");
    ends.end(app);
    answered_made_then_gone(before, || {
        let window = AgileReference::new(window.element()).expect("an agile reference");
        let names = Subscription::Properties {
            properties: vec![UIA_NamePropertyId],
            callback: Arc::new(|_, _| {}),
        };
        Registration::with_parts(
            vec![Part::shaped::<PropertyEvent>(names)],
            Scope::Subtrees(vec![window]),
        )
        .map(drop)
    });
}

#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_registration_over_a_closed_applications_window_is_answered() {
    a_registration_over_an_ended_applications_window_is_answered(Ends::Closed);
}

#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_registration_over_a_killed_applications_window_is_answered() {
    a_registration_over_an_ended_applications_window_is_answered(Ends::Killed);
}

/// A live read of an element, one provider call, which mockapp holds and never
/// answers, fails as timed out once the process's transaction timeout has
/// passed, not twice it. The product's setting is pinned by verbatim-uia's
/// `a_client_waits_the_connection_and_transaction_timeouts`; the test then sets
/// it to [`SHORT`] by the same call.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_held_read_ends_at_the_transaction_timeout() {
    let mut app = MockApp::start(Api::Uia);
    let window = app.window();
    let (ready, element_made) = mpsc::channel();
    let (go, held) = mpsc::channel::<()>();
    let reading = std::thread::spawn(move || {
        on_platform(move |platform| {
            shorten_the_transaction_timeout();
            // Made before the hold, so that the held call is a transaction,
            // not a connection.
            let element = platform
                .window_element(window, &[uia::NAME])
                .expect("mockapp's window's element");
            ready.send(()).expect("the test waits");
            held.recv().expect("mockapp holds its next call");
            let started = Instant::now();
            let read = platform.current(&element, uia::HAS_KEYBOARD_FOCUS, Access::IgnoreDefault);
            (read, started.elapsed())
        })
    });
    element_made.recv_timeout(WAIT).expect("the element");
    app.hold();
    go.send(()).expect("the reader waits");
    let call = app.held();
    let (read, took) = reading.join().expect("the reader's thread");
    app.release();
    println!("RESULT the held read ended after {took:?}");
    assert_eq!(call, "GetPropertyValue", "the call held is the read");
    assert_eq!(read, Err(CallError::Failed(AppFailure::TimedOut)));
    assert!(took >= SHORT && took < SHORT * 2, "ended after {took:?}");
}

/// Sets the process's transaction timeout to [`SHORT`], as verbatim-uia's
/// first client set the product's.
#[expect(unsafe_code, reason = "the setting is a raw COM call")]
fn shorten_the_transaction_timeout() {
    let client = Uia::new().expect("a client");
    let client: IUIAutomation2 = client.client().cast().expect("IUIAutomation2");
    let short = u32::try_from(SHORT.as_millis()).expect("a short time");
    // SAFETY: a live client; the timeout is a plain integer.
    unsafe { client.SetTransactionTimeout(short) }.expect("the timeout is set");
}

/// A follow's registration, whose call mockapp holds and never answers, is
/// answered once UI Automation's connection timeout has passed, not twice it,
/// so no other call of it waited; and while the call is still held, the next
/// follow, asked for behind it on the one registration thread, is made in
/// another application without waiting the timeout again, and hears its event.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_held_registration_ends_at_the_connection_timeout_and_the_next_is_made() {
    let mut app = MockApp::start(Api::Uia);
    let mut next = MockApp::start_beside(&app);
    let (sent, heard) = mpsc::channel();
    let mut reader = Reader::delivering(Arc::new(move |delivered| {
        // The test may have stopped waiting; a later event goes nowhere.
        let _ = sent.send(delivered);
    }));
    let (notes, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let (notes, _) = node_of(&mut |steps| reader.keep(steps), &notes);
    let (other, mut kept_too) = reached(&next, Child::Notes, |steps| reader.keep(steps));
    let (other, _) = node_of(&mut |steps| reader.keep(steps), &other);
    let opened = reader.run(follow(&notes));
    let opened_next = reader.run(follow_as(&other, NEXT));

    app.hold();
    let started = Instant::now();
    reader.registers(opened);
    reader.registers(opened_next);
    let call = app.held();
    let answer = || {
        let answer = reader.answers().recv_timeout(WAIT);
        (answer.expect("an answer"), started.elapsed())
    };
    let (first, first_took) = answer();
    let (second, second_took) = answer();
    println!("RESULT {first:?} after {first_took:?}, {second:?} after {second_took:?}");
    next.apply("set-name notes Renamed");
    let event = heard.recv_timeout(WAIT).expect("the next follow's event");
    app.release();
    reader.unregister(request(FOLLOW));
    reader.unregister(request(NEXT));
    reader.release_all(&mut [&mut kept, &mut kept_too]);

    assert_eq!(call, "FragmentRoot", "the call held is the registration's");
    // UI Automation reports a call its timeout ended as made.
    assert_eq!((first.number, first.made), (request(FOLLOW), Ok(())));
    assert_eq!((second.number, second.made), (request(NEXT), Ok(())));
    assert_eq!(event.number, request(NEXT));
    assert_eq!(event.heard.about.kind(), EventKind::UiaPropertyChanged);
    let twice = UIA_CONNECTION_TIMEOUT * 2;
    assert!(
        first_took >= UIA_CONNECTION_TIMEOUT && second_took < twice,
        "the held one answered after {first_took:?}, the next after {second_took:?}"
    );
}
