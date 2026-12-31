//! How a registration and a read through UI Automation end when the
//! application has closed or never answers: each is answered, a held one at
//! the time limit the process set for it (`verbatim_uia::UIA_CONNECTION_TIMEOUT`,
//! `verbatim_uia::UIA_TRANSACTION_TIMEOUT`), while mockapp still holds the call;
//! what the raw calls answer that read a text's controls and the elements a
//! property names; that a window's element, asked by its handle, is the one its
//! own focus event names; that an event's value is UI Automation's to free; and
//! that each call Verbatim makes that fills a cache answers when the element it
//! starts from, or the one it would answer, has gone. None ends the process, as
//! `GetChildrenBuildCache` does, which Verbatim therefore never calls
//! (`experiments/a-ranges-children-with-a-cache-end-the-process-when-one-has-gone`).
//! Left out of those is `GetRootElementBuildCache`, whose element, the
//! desktop's, does not go.
//!
//! The limits are settings of the process, and nextest gives each test one of
//! its own.

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use verbatim_live::reader::platform::{Element, WinPlatform};
use verbatim_model::WindowHandle;
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::fixtures::request;
use verbatim_reader_rules::answers::value;
use verbatim_reader_rules::platform::{Access, Call, CallError, Condition, Value, cached};
use verbatim_reader_rules::role::FollowRegistered;
use verbatim_reader_rules::values::uia;
use verbatim_uia::{
    ElementExt as _, Held, InMta, Part, Registration, Scope, Subscription, UIA_CONNECTION_TIMEOUT,
    Uia, Variant,
};
use verbatim_win32::threads::Mta;
use verbatim_windows_calls::api::uia::{
    CachedFailure, ConditionValue, TreeStep, UiaAttributeId, UiaPropertyId,
};
use verbatim_windows_calls::failure::AppFailure;
use verbatim_windows_calls::utf16::Utf16;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation2, IUIAutomationElement, IUIAutomationTextPattern, IUIAutomationTextRange3,
    TreeScope_Descendants, UIA_AutomationIdPropertyId, UIA_ControllerForPropertyId,
    UIA_NamePropertyId, UIA_NativeWindowHandlePropertyId, UIA_TextPatternId,
    UIA_ValueValuePropertyId,
};
use windows::core::{AgileReference, BSTR, IUnknown, Interface as _};

use crate::common::control::Controls;
use crate::common::{
    Api, Child, FOLLOW, MockApp, OwnWindow, Reader, WAIT, bring_to_front, follow, follow_as,
    node_of, on_platform, reached,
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
    let mut next = MockApp::start_shown(Api::Uia);
    let mut app = MockApp::start_shown_beside(&next);
    let _own = app.in_front();
    app.focus_child(Child::Notes);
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
    let _own = next.in_front();
    next.focus_child(Child::Notes);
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
    answered_made_then_gone(before, || renamed_over(&window).map(drop));
}

/// A registration for the name changes in `window`'s subtree, by verbatim-uia.
fn renamed_over(window: &IUIAutomationElement) -> Call<Registration> {
    let window = AgileReference::new(window).expect("an agile reference");
    let names = Subscription::Properties {
        properties: vec![UIA_NamePropertyId],
        callback: Arc::new(|_, _| {}),
    };
    Registration::with_parts(
        vec![Part::by_ids(names, &[UIA_NamePropertyId.0])],
        Scope::Subtrees(vec![window]),
    )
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
    shorten_the_transaction_timeout();
    let reading = std::thread::spawn(move || {
        on_platform(move |platform| {
            // Made before the hold, so that the held call is a transaction,
            // not a connection.
            let element = platform
                .connecting()
                .expect("an outpost\'s")
                .window_element(window, &[uia::NAME])
                .expect("mockapp's window's element");
            ready.send(()).expect("the test waits");
            held.recv().expect("mockapp holds its next call");
            let started = Instant::now();
            let read = platform.current(&element, uia::HAS_KEYBOARD_FOCUS, Access::AbsentIfLacking);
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

/// A registration of verbatim-uia's own whose call mockapp holds and never
/// answers ends once UI Automation's connection timeout has passed, not twice
/// it, and UI Automation reports it as made.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_held_registration_ends_at_the_connection_timeout() {
    let mut app = MockApp::start(Api::Uia);
    let client = Uia::new().expect("a client");
    let window = client.window_live(isize::from(app.window()));
    let window = window.expect("mockapp's window's element");
    app.hold();
    let started = Instant::now();
    let made = renamed_over(&window);
    let took = started.elapsed();
    let call = app.held();
    app.release();
    assert_eq!(call, "FragmentRoot", "the call held is the registration's");
    assert_eq!(made.map(drop), Ok(()));
    assert!(
        took >= UIA_CONNECTION_TIMEOUT && took < UIA_CONNECTION_TIMEOUT * 2,
        "ended after {took:?}"
    );
}

/// A follow whose first call, the registration thread's lookup of the focused
/// element, mockapp holds and never answers is answered as timed out once UI
/// Automation's connection timeout has passed, not twice it, so no other call
/// of it waited; and while the call is still held, the follow's removal and
/// the next follow, asked for behind it on the one registration thread as when
/// the user leaves a hung application, wait no timeout again: the next is made
/// in another application, and hears its event.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_held_follow_ends_at_the_connection_timeout_and_the_next_is_made() {
    let mut app = MockApp::start_shown(Api::Uia);
    let mut next = MockApp::start_shown_beside(&app);
    let _own = app.in_front();
    app.focus_child(Child::Notes);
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
    let call = app.held();
    let _own = next.in_front();
    next.focus_child(Child::Notes);
    reader.registers(opened_next);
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

    assert_eq!(call, "GetObject", "the call held is the lookup's");
    let timed_out = Err(CallError::Failed(AppFailure::TimedOut));
    assert_eq!((first.number, first.made), (request(FOLLOW), timed_out));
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
    let root = platform
        .connecting()
        .expect("an outpost\'s")
        .window_element(window, &[])
        .expect("the window");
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
        let root = platform
            .connecting()
            .expect("an outpost\'s")
            .window_element(window, &[])
            .expect("the window");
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
            let read = cached(api, element, uia::AUTOMATION_ID, Access::DefaultIfLacking);
            read.or_fail().expect("its id")
        };
        let ids: Vec<_> = children.iter().map(id).collect();
        let expected = ["fruit", "bread"].map(|id| Value::Text(id.to_owned()));
        assert_eq!(ids, expected);

        let fruit = api.range_from_child(&pattern, &children[0]);
        let fruit = fruit.expect("made").expect("a read").expect("a range");
        let around = api.enclosing_element(&fruit, &request);
        let around = around.expect("made").expect("a read").expect("an element");
        let around = cached(api, &around, uia::AUTOMATION_ID, Access::DefaultIfLacking);
        let around = around.or_fail().expect("its id");
        assert_eq!(around, Value::Text("fruit".to_owned()));

        let asked = vec![WEIGHT, STRIKETHROUGH, uia::attribute::IS_READ_ONLY];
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
        let root = platform
            .connecting()
            .expect("an outpost\'s")
            .window_element(window, &[])
            .expect("the window");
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

/// What is read of an element answered: what Verbatim asks of any.
const CACHE: &[UiaPropertyId] = &[uia::CONTROL_TYPE, uia::AUTOMATION_ID, uia::NATIVE_WINDOW];

/// How a call ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    /// It answered an element.
    Element,
    /// It answered that there is none.
    None,
    /// It failed as on an element that has gone.
    Gone,
    /// It failed otherwise.
    Failed,
}

#[expect(clippy::needless_pass_by_value, reason = "what a call answered")]
fn ended<T>(answer: Call<Option<T>>) -> Ended {
    match answer {
        Ok(Some(_)) => Ended::Element,
        Ok(None) => Ended::None,
        Err(CallError::Gone(_)) => Ended::Gone,
        Err(
            CallError::Failed(_) | CallError::Refused | CallError::Defect | CallError::Missed(_),
        ) => Ended::Failed,
    }
}

/// How `then` ends on a platform, given what `first` found of `app` there
/// before `change` was made to it.
fn after<T>(
    app: &mut MockApp,
    first: impl FnOnce(&mut WinPlatform, WindowHandle) -> T + Send + 'static,
    change: &str,
    then: impl FnOnce(&mut WinPlatform, T) -> Ended + Send + 'static,
) -> Ended {
    let window = app.window();
    let (tell, told) = mpsc::channel();
    let (go, gone) = mpsc::channel();
    let ended = std::thread::spawn(move || {
        on_platform(move |platform| {
            let found = first(platform, window);
            tell.send(()).expect("the test waits");
            gone.recv_timeout(WAIT).expect("the change is made");
            then(platform, found)
        })
    });
    told.recv_timeout(WAIT).expect("the platform finds it");
    app.apply(change);
    go.send(()).expect("the platform waits");
    ended.join().expect("the platform answers")
}

/// How `step` from the element `from` ends once `gone` has gone where it
/// stands, which its parent still lists.
fn stepped(
    from: &'static str,
    step: TreeStep,
    view: impl FnOnce() -> Condition + Send + 'static,
    gone: &'static str,
) -> Ended {
    after(
        &mut MockApp::start_page(),
        move |platform, window| named(platform, window, from, &[]),
        &format!("disconnect {gone}"),
        move |platform, start| ended(platform.walk(&start, step, &view(), CACHE)),
    )
}

/// A step that reaches an element that has gone, and one from such an element.
#[track_caller]
fn assert_step(step: TreeStep, from: &'static str, to: &'static str, expected: (Ended, Ended)) {
    let reached = stepped(from, step, || Condition::Raw, to);
    let left = stepped(from, step, || Condition::Raw, from);
    assert_eq!((reached, left), expected);
}

#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_step_to_a_parent_answers() {
    assert_step(
        TreeStep::Parent,
        "apple",
        "inner",
        (Ended::Gone, Ended::None),
    );
}

#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_step_to_a_next_sibling_answers() {
    assert_step(TreeStep::Next, "fruit", "bread", (Ended::Gone, Ended::None));
}

#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_step_to_a_previous_sibling_answers() {
    assert_step(
        TreeStep::Previous,
        "bread",
        "fruit",
        (Ended::Gone, Ended::None),
    );
}

#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_step_to_a_first_child_answers() {
    assert_step(
        TreeStep::FirstChild,
        "inner",
        "apple",
        (Ended::Gone, Ended::None),
    );
}

#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_step_to_a_last_child_answers() {
    assert_step(
        TreeStep::LastChild,
        "inner",
        "pear",
        (Ended::Gone, Ended::None),
    );
}

/// The ids of the children of the page's inner list, all asked in one call once
/// `change` was made.
fn children_after(change: &str) -> Result<Vec<Value>, Ended> {
    let (tell, told) = mpsc::channel();
    let end = after(
        &mut MockApp::start_page(),
        |platform, window| named(platform, window, "inner", &[]),
        change,
        move |platform, inner| {
            let children = platform.children(&inner, &Condition::Control);
            let ids = children.as_ref().ok().map(|children| {
                let id = |child| {
                    let child = platform.refresh(child, &[uia::AUTOMATION_ID])?;
                    let api = platform.api();
                    cached(api, &child, uia::AUTOMATION_ID, Access::DefaultIfLacking).or_fail()
                };
                children.iter().map(id).collect::<Call<Vec<_>>>()
            });
            tell.send(ids).expect("the test waits");
            ended(children.map(Some))
        },
    );
    match told.recv().expect("the platform answered") {
        Some(ids) => Ok(ids.expect("their ids")),
        None => Err(end),
    }
}

/// An element's children in one call: each in order, none of
/// an element that has gone, and none at all where it still lists one that has.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn an_elements_children_answer() {
    let ids = ["apple", "pear"].map(|id| Value::Text(id.to_owned()));
    assert_eq!(children_after("slow 0"), Ok(ids.to_vec()));
    assert_eq!(children_after("disconnect inner"), Ok(Vec::new()));
    assert_eq!(children_after("disconnect pear"), Err(Ended::Gone));
}

/// The nearest ancestor a condition matches: that ancestor gone, one below it
/// gone, and the start gone, which fails with `E_FAIL`.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_normalize_answers() {
    let list = || {
        Condition::Property(
            uia::AUTOMATION_ID,
            ConditionValue::Text(Utf16::from("list")),
        )
    };
    let ends =
        ["list", "inner", "apple"].map(|gone| stepped("apple", TreeStep::Normalize, list, gone));
    assert_eq!(ends, [Ended::Gone, Ended::Gone, Ended::Failed]);
}

/// The cache of an element that has gone, filled again.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_cache_filled_again_answers() {
    let end = after(
        &mut MockApp::start_page(),
        |platform, window| named(platform, window, "news", &[]),
        "disconnect news",
        |platform, news| ended(platform.refresh(&news, CACHE).map(Some)),
    );
    assert_eq!(end, Ended::Gone);
}

/// The element around a range, here the link the range is in.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn an_enclosing_element_answers() {
    let end = after(
        &mut MockApp::start_page(),
        |platform, window| {
            let page = named(platform, window, "page", &[]);
            let news = named(platform, window, "news", &[]);
            let pattern = platform.text_pattern(&page).expect("a read");
            let inside = platform.range_of_child(&pattern.expect("a text"), &news);
            inside.expect("a read").expect("a range")
        },
        "disconnect news",
        |platform, inside| ended(platform.enclosing_element(&inside, CACHE)),
    );
    assert_eq!(end, Ended::Gone);
}

/// The search down from the desktop's root for a window's element, by its handle: a
/// child window is found under the window it is in, and one that the control view
/// leaves out is found. For one that has closed, and for one whose application was
/// killed, it finds none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_search_from_the_root_answers() {
    let handle = UIA_NativeWindowHandlePropertyId.0;
    let found = |window: WindowHandle| {
        let client = Uia::new().expect("a client");
        let request = client.id_request(&[handle]).expect("a request");
        let answer = client.window_element_from_root(isize::from(window), &request);
        answer.expect("a search").map(|found| {
            let Ok(Held::Value(handle)) = found.cached(handle) else {
                panic!("its handle is not cached: {found:?}");
            };
            i32::try_from(&handle).expect("a handle")
        })
    };
    let own = |window: WindowHandle| Some(i32::try_from(isize::from(window)).expect("a handle"));
    let app = MockApp::start_controls();
    let [closed, button] = [app.window(), Controls::of(&app).save];
    assert_eq!([closed, button].map(found), [closed, button].map(own));
    app.quit();
    assert_eq!([closed, button].map(found), [None, None]);
    let app = MockApp::start_raw_window();
    assert_eq!(found(app.window()), own(app.window()));
    let killed = app.window();
    drop(app);
    assert_eq!(found(killed), None);
}

/// The element of a window that has closed, and of one whose application was
/// killed.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_windows_element_answers() {
    let of = |window: WindowHandle| {
        on_platform(move |platform| {
            ended(
                platform
                    .connecting()
                    .expect("an outpost\'s")
                    .window_element(window, CACHE)
                    .map(Some),
            )
        })
    };
    let mut app = MockApp::start_page();
    let closed = app.thread_window();
    app.close(closed);
    assert_eq!(
        of(WindowHandle::new(closed).expect("a window")),
        Ended::Gone
    );
    let killed = app.window();
    drop(app);
    assert_eq!(of(killed), Ended::Gone);
}

/// The focus, an element that has gone where it stands.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn the_focus_answers() {
    let _own = OwnWindow::show_in_front();
    let mut app = MockApp::start_shown(Api::Uia);
    bring_to_front(app.window());
    app.apply(&format!("focus {}", Child::Notes.id()));
    let end = after(
        &mut app,
        |platform, _| {
            let focus = platform
                .connecting()
                .expect("an outpost\'s")
                .focused(&[uia::NAME])
                .expect("the focus");
            let kind = cached(platform.api(), &focus, uia::NAME, Access::DefaultIfLacking);
            let name = kind.or_fail().expect("its name");
            assert_eq!(name, Value::Text("Notes".to_owned()));
        },
        &format!("disconnect {}", Child::Notes.id()),
        |platform, ()| {
            ended(
                platform
                    .connecting()
                    .expect("an outpost\'s")
                    .focused(CACHE)
                    .map(Some),
            )
        },
    );
    assert_eq!(end, Ended::Gone);
}

/// Set in the process the test below starts, which makes the call.
const CALLS: &str = "VERBATIM_MATRIX_CALLS_CHILDREN_WITH_A_CACHE";

/// `GetChildrenBuildCache` ends the process that calls it when a child of the
/// range has gone, by a C++ exception no caller in Rust can catch, where
/// `GetChildren` fails. When this fails, Windows no longer does so, and
/// `children_in_range` could fill its children's caches in one call.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
#[expect(unsafe_code, reason = "a call Verbatim never makes has no wrapper")]
fn a_ranges_children_with_a_cache_end_the_process() {
    if std::env::var_os(CALLS).is_none() {
        let name = "uia::facts::a_ranges_children_with_a_cache_end_the_process";
        let run = std::process::Command::new(std::env::current_exe().expect("this program"))
            .args(["--exact", name, "--ignored", "--nocapture"])
            .env(CALLS, "1")
            .output()
            .expect("the process that calls it");
        let said = String::from_utf8_lossy(&run.stdout);
        assert!(said.contains("RESULT called once"), "{run:?}");
        assert!(said.contains("RESULT calling again"), "{run:?}");
        assert!(!said.contains("RESULT answered"), "{run:?}");
        println!("RESULT {}", run.status);
        assert!(!run.status.success());
        return;
    }
    let mut app = MockApp::start_page();
    let client = Uia::new().expect("a client");
    let window = client.window_live(isize::from(app.window()));
    let window = window.expect("mockapp's window");
    let page = VARIANT::from(BSTR::from("page"));
    let page = client.property_condition(UIA_AutomationIdPropertyId, &page);
    let page = window.find_first(TreeScope_Descendants, &page.expect("a condition"));
    let page = page.expect("a search").expect("the page");
    // SAFETY: a live element, asked for its text pattern.
    let text = unsafe { page.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) };
    // SAFETY: the live pattern of a live element.
    let whole = unsafe { text.expect("a text").DocumentRange() };
    let whole = whole.expect("its range");
    let whole: IUIAutomationTextRange3 = whole.cast().expect("a range of Windows 10's");
    // SAFETY: a live client, asked for a request of its own.
    let request = unsafe { client.client().CreateCacheRequest() }.expect("a request");
    // SAFETY: a live range and request.
    let children = unsafe { whole.GetChildrenBuildCache(&request) };
    println!("RESULT called once: {}", children.is_ok());
    app.apply("disconnect fruit");
    app.apply("disconnect list");
    println!("RESULT calling again");
    // SAFETY: as above; that it throws is what is tested.
    let children = unsafe { whole.GetChildrenBuildCache(&request) };
    println!("RESULT answered: {}", children.is_ok());
}

/// The focus event a window's own element sends names it by the runtime id that
/// the window's element, asked for by its handle, has: how Core finds a focus
/// with its own window whose program reports another element focused
/// (`machinery/focus.rs`, `gain_element`).
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_windows_element_by_handle_has_the_runtime_id_of_its_own_focus_event() {
    let (mut app, _own, listener) = super::event_uia_focus::in_front();
    app.apply("focus root");
    let heard = listener.focuses(app.process(), 1).remove(0);
    let window = app.window();
    let found = on_platform(move |platform| {
        let element = platform
            .connecting()
            .expect("an outpost\'s")
            .window_element(window, &[]);
        platform.runtime_id(&element.expect("the window's element"))
    });
    assert_eq!(found, Ok(heard.object.runtime_id));
}

/// The runtime id of a range's child, answered with no cache, is known when it
/// is first asked for: the application has one child no longer, as filling its
/// cache shows, and its id is answered all the same. So the walk of a text's
/// controls counts it as no call.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_childs_first_runtime_id_asks_nothing_of_the_application() {
    let end = after(
        &mut MockApp::start_page(),
        |platform, window| {
            let page = named(platform, window, "page", &[]);
            let whole = platform.document(&page).expect("a read");
            let children = platform.children_in_range(&whole.expect("a text"));
            children.expect("the children")
        },
        "disconnect list",
        |platform, children| {
            let ids = children.iter().map(|child| platform.runtime_id(child));
            assert!(ids.collect::<Vec<_>>().iter().all(Result::is_ok));
            let mut ends = children
                .iter()
                .map(|child| ended(platform.refresh(child, CACHE).map(Some)));
            ends.find(|end| *end != Ended::Element)
                .unwrap_or(Ended::Element)
        },
    );
    assert_eq!(end, Ended::Gone);
}

/// An object that an event's value holds loses no reference by the handler's
/// return: UI Automation alone frees the value, on its queue's one thread, before
/// it calls the next event's handler. The next here brings a string, read in full.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn an_events_object_keeps_its_references() {
    /// The references the callback keeps, more than one so that a reference too
    /// few leaves an object to count.
    const KEPT: u32 = 4;
    let mut app = MockApp::start_changes();
    let client = Uia::new().expect("a client");
    let window = client.window_live(isize::from(app.window()));
    let window = AgileReference::new(&window.expect("mockapp's window's element"));
    let (sent, heard) = mpsc::channel();
    let values = Subscription::PropertyValues {
        properties: vec![UIA_ControllerForPropertyId, UIA_ValueValuePropertyId],
        callback: Arc::new(move |_, _, value| {
            let mta = Mta::join().expect("the apartment");
            let value = match Variant::of(value) {
                Variant::Unknown(object) => {
                    let object = InMta::new(&mta, object);
                    Ok((0..KEPT).map(|_| object.clone()).collect::<Vec<_>>())
                }
                other => Err(format!("{other:?}")),
            };
            // The test may have stopped waiting; a later event goes nowhere.
            let _ = sent.send(value);
        }),
    };
    let registration = Registration::with_parts(
        vec![Part::by_ids(values, &[])],
        Scope::Subtrees(vec![window.expect("an agile reference")]),
    );
    let registration = registration.expect("the registration is made");
    app.apply(r#"raise notes 30104 ["level"]"#);
    app.apply(r#"raise notes 30045 "Old""#);
    let kept = heard.recv_timeout(WAIT).expect("the first change arrives");
    let next = heard.recv_timeout(WAIT).expect("the next change arrives");
    drop(registration);
    assert_eq!(next.err().as_deref(), Some(r#"Text("Old")"#));
    let mta = Mta::join().expect("the apartment");
    let mut kept = kept.expect("an object");
    let held = references(kept[0].get(&mta));
    if held < KEPT {
        // One was released already, so releasing each would be one too many.
        std::mem::forget(kept.pop());
    }
    assert_eq!(held, KEPT, "the references held after the handler returned");
}

/// The references held to `object`.
#[expect(unsafe_code, reason = "only the raw calls give the count")]
fn references(object: &IUnknown) -> u32 {
    let table = object.vtable();
    // SAFETY: a live object's own table, and its reference released below.
    unsafe { (table.AddRef)(object.as_raw()) };
    // SAFETY: the same; the reference just added.
    unsafe { (table.Release)(object.as_raw()) }
}
