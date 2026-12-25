//! How a registration and a read through UI Automation end when the
//! application has closed or never answers: each is answered, a held one at
//! the time limit the process set for it (`verbatim_uia::UIA_CONNECTION_TIMEOUT`,
//! `verbatim_uia::UIA_TRANSACTION_TIMEOUT`), while mockapp still holds the call;
//! and what the raw calls answer that read a text's controls and the elements a
//! property names.
//!
//! The limits are settings of the process, and nextest gives each test one of
//! its own.

mod gone;

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use verbatim_live::reader::platform::{Element, WinPlatform};
use verbatim_model::WindowHandle;
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::fixtures::request;
use verbatim_reader_rules_rewrite::answers::value;
use verbatim_reader_rules_rewrite::platform::{Access, Call, CallError, Condition, Value, cached};
use verbatim_reader_rules_rewrite::role::FollowRegistered;
use verbatim_reader_rules_rewrite::values::uia;
use verbatim_uia::{Part, Registration, Scope, Subscription, UIA_CONNECTION_TIMEOUT, Uia};
use verbatim_windows_calls::api::uia::{
    CachedFailure, ConditionValue, TreeStep, UiaAttributeId, UiaPropertyId,
};
use verbatim_windows_calls::failure::AppFailure;
use verbatim_windows_calls::utf16::Utf16;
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
/// answered without waiting out a timeout, as made or as on an object that is
/// gone, and in the end as gone.
///
/// UI Automation reported them as made for 495 to 506 milliseconds after the
/// lookup on both of GitHub's runners (2026-12-24), however the application
/// ended and whether or not the element was read in between. That time is
/// Windows' own and nothing of Verbatim's relies on it, so it is printed, not
/// checked.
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
        let window = AgileReference::new(&window).expect("an agile reference");
        let names = Subscription::Properties {
            properties: vec![UIA_NamePropertyId],
            callback: Arc::new(|_, _| {}),
        };
        Registration::with_parts(
            vec![Part::by_ids(names, &[UIA_NamePropertyId.0])],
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
/// so no other call of it waited; and while the call is still held, the
/// follow's removal and the next follow, asked for behind it on the one
/// registration thread as when the user leaves a hung application, wait no
/// timeout again: the next is made in another application, and hears its event.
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
    reader.unregister(request(FOLLOW));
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

/// The element of mockapp's window whose automation id is `id`, `cache`
/// cached, out of the control view or not.
fn named(
    platform: &mut WinPlatform,
    window: WindowHandle,
    id: &str,
    cache: &[UiaPropertyId],
) -> Element {
    let root = platform.window_element(window, &[]).expect("the window");
    let id = ConditionValue::Text(Utf16::from(id));
    let view = Condition::Property(uia::AUTOMATION_ID, id);
    let found = platform.walk(&root, TreeStep::FirstChild, &view, cache);
    found.expect("a walk").expect("the element")
}

/// The raw calls that read a text's controls, as the live API makes them, over
/// mockapp's page: the children of a range and the element around it, each
/// with its cache filled; the range of a child, and the failure for an element
/// that is not in the text; and several attributes in one call, in the order
/// asked, one mixed and one not supported among them.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_texts_controls_are_read_by_raw_calls() {
    const WEIGHT: UiaAttributeId = UiaAttributeId(40007);
    const STRIKETHROUGH: UiaAttributeId = UiaAttributeId(40026);
    /// `E_INVALIDARG`.
    const INVALID: i32 = 0x8007_0057_u32.cast_signed();
    let app = MockApp::start_page();
    let window = app.window();
    on_platform(move |platform| {
        let page = named(platform, window, "page", &[]);
        let list = named(platform, window, "list", &[]);
        let root = platform.window_element(window, &[]).expect("the window");
        let whole = platform.document(&page).expect("a read").expect("a text");
        let api = platform.api();
        let pattern = api.text_pattern(&page).expect("made").expect("a read");
        let pattern = pattern.expect("a text pattern");
        let request = api.cache_request(&vec![uia::AUTOMATION_ID]);
        let request = request.expect("made").expect("a request");

        let inside = api.range_from_child(&pattern, &list);
        let inside = inside.expect("made").expect("a read").expect("a range");
        let text = api.text(&inside, &-1).expect("made").expect("a read");
        let expected = "\u{2022} Fruit\n\u{25e6} Apple\n\u{25e6} Pear\n\u{2022} Bread";
        assert_eq!(text, Utf16::from(expected));
        let outside = api.range_from_child(&pattern, &root).expect("made");
        assert_eq!(outside.err(), Some(INVALID));

        let children = api.children_in_range(&inside).expect("made");
        let fill = |child| api.refill(child, &request).expect("made");
        let children = children.expect("a read");
        let children = children.iter().map(fill);
        let children: Vec<_> = children.map(|child| child.expect("a read")).collect();
        let id = |element| {
            let read = cached(api, element, uia::AUTOMATION_ID, Access::Plain);
            read.or_fail().expect("its id")
        };
        let ids: Vec<_> = children.iter().map(id).collect();
        let expected = ["fruit", "bread"].map(|id| Value::Text(id.to_owned()));
        assert_eq!(ids, expected);

        let fruit = api.range_from_child(&pattern, &children[0]);
        let fruit = fruit.expect("made").expect("a read").expect("a range");
        let around = api.enclosing_element(&fruit, &request);
        let around = around.expect("made").expect("a read").expect("an element");
        let around = cached(api, &around, uia::AUTOMATION_ID, Access::Plain);
        let around = around.or_fail().expect("its id");
        assert_eq!(around, Value::Text("fruit".to_owned()));

        let asked = vec![WEIGHT, STRIKETHROUGH, uia::IS_READ_ONLY];
        for (range, weight) in [(&whole, Value::Mixed), (&inside, Value::I4(400))] {
            let values = api.attribute_values(range, &asked);
            let values = values.expect("made").expect("a read");
            let decoded: Vec<_> = values
                .iter()
                .map(|raw| value(raw).expect("a value"))
                .collect();
            println!("RESULT {decoded:?}");
            assert_eq!(decoded.len(), asked.len());
            assert_eq!(decoded[0], weight);
            assert_eq!(decoded[1], Value::Absent);
        }
    });
}

/// A cached property whose value is an element, or a list of them, names them
/// with no call into the application: each has its own runtime id. One that the
/// element does not have is not supported, and one its request did not hold is
/// told so.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_cached_property_names_its_elements() {
    let app = MockApp::start_details(Api::Uia);
    let window = app.window();
    on_platform(move |platform| {
        let asked = [uia::CONTAINING_GRID, uia::COLUMN_HEADER_ITEMS];
        let root = platform.window_element(window, &[]).expect("the window");
        let mut child = |id: &str, cache: &[UiaPropertyId]| {
            let name = Condition::Property(uia::NAME, ConditionValue::Text(Utf16::from(id)));
            let found = platform.walk(&root, TreeStep::FirstChild, &name, cache);
            found.expect("a walk").expect("the element")
        };
        let grid = child("Files", &asked);
        let cell = child("Disks", &asked);
        let grid_id = platform.runtime_id(&grid).expect("its id");
        let cell_id = platform.runtime_id(&cell).expect("its id");
        let named = platform.cached_elements(&cell, uia::CONTAINING_GRID);
        let named = named.expect("a read").expect("a grid");
        assert_eq!(named.len(), 1);
        assert_eq!(platform.runtime_id(&named[0]).expect("its id"), grid_id);
        let headers = platform.cached_elements(&cell, uia::COLUMN_HEADER_ITEMS);
        let headers = headers.expect("a read").expect("headers");
        assert_eq!(headers.len(), 3);
        assert_eq!(platform.runtime_id(&headers[0]).expect("its id"), cell_id);
        assert_eq!(platform.runtime_id(&headers[2]).expect("its id"), grid_id);
        let none = platform.cached_elements(&grid, uia::COLUMN_HEADER_ITEMS);
        assert!(none.expect("a read").is_none());
        let unasked = platform
            .api()
            .cached_elements(&cell, &uia::ROW_HEADER_ITEMS);
        assert!(matches!(
            unasked.expect("made"),
            Err(CachedFailure::NotRequested)
        ));
    });
}
