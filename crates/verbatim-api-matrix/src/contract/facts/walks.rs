//! What a program sees of a window's children, beside what calls see: the parts
//! that UI Automation adds, and child windows, of the window's own thread and of
//! another. The walk down stays on calls by it. A program that walks sideways
//! misses nothing if a call asks again at its end, and one that walks down only
//! if a call also takes the step down from a window it is given
//! (`experiments/a-program-ends-its-walk-at-another-threads-child-window/`).

use verbatim_uia::{Uia, runtime_id};
use verbatim_uia_rops::{Builder, Error, NavigationDirection, Status, Value};
use windows::Win32::Foundation::{E_UNEXPECTED, HWND};
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, TreeScope_Children, UIA_NamePropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, SW_SHOWNA, SetParent, SetWindowLongPtrW, ShowWindow, WS_CHILD,
};
use windows::core::HRESULT;

use super::{GONE, Page, go, link, run, text};
use crate::common::MockApp;

type Id = Vec<i32>;

fn id(element: &IUIAutomationElement) -> Id {
    runtime_id(element).expect("a runtime id")
}

/// The children of `element` in the raw view, by one call.
#[expect(
    unsafe_code,
    clippy::multiple_unsafe_ops_per_block,
    reason = "raw COM calls on a live element"
)]
fn by_a_call(client: &Uia, element: &IUIAutomationElement) -> Vec<Id> {
    let raw = client.raw_condition().expect("a condition");
    // SAFETY: a live element and a live condition.
    unsafe {
        let request = client.client().CreateCacheRequest().expect("a request");
        // Without it only the control view is searched.
        request.SetTreeFilter(&raw).expect("the raw view");
        let found = element.FindAllBuildCache(TreeScope_Children, &raw, &request);
        let found = found.expect("the children");
        (0..found.Length().expect("a count"))
            .map(|at| id(&found.GetElement(at).expect("a child")))
            .collect()
    }
}

/// What a program answers beside an element: the first child and each next one,
/// the last child, and the parent.
#[derive(Debug, PartialEq, Eq)]
struct Around {
    children: Vec<Id>,
    last: Option<Id>,
    parent: Option<Id>,
}

fn by_program(element: &IUIAutomationElement) -> Around {
    let mut b = Builder::new();
    let element = b.import_element(element);
    let [children, ends] = [(); 2].map(|()| {
        let list = b.new_array();
        b.add_to_results(list)
    });
    let at = b.new_null_element();
    let first = b.navigate(element, NavigationDirection::FirstChild);
    b.set(at, first);
    b.while_(
        |b| {
            let none = b.is_null(at);
            b.not(none)
        },
        |b| {
            b.array_append(children, at);
            let next = b.navigate(at, NavigationDirection::NextSibling);
            b.set(at, next);
        },
    );
    for end in [NavigationDirection::LastChild, NavigationDirection::Parent] {
        let end = b.navigate(element, end);
        b.array_append(ends, end);
    }
    let ran = run(b);
    let ids = |list: Vec<Value>| -> Vec<Option<Id>> {
        list.iter()
            .map(|value| {
                if let Value::Element(element) = value {
                    Some(id(element.with_defaults()))
                } else {
                    assert!(matches!(value, Value::Null), "{value:?}");
                    None
                }
            })
            .collect()
    };
    let mut ends = ids(ran.get(ends).expect("the ends")).into_iter();
    Around {
        children: ids(ran.get(children).expect("the children"))
            .into_iter()
            .flatten()
            .collect(),
        last: ends.next().flatten(),
        parent: ends.next().flatten(),
    }
}

#[expect(unsafe_code, reason = "a raw COM call on a live element")]
fn next_by_a_call(client: &Uia, element: &IUIAutomationElement) -> IUIAutomationElement {
    let walker = client.raw_view_walker().expect("a walker");
    // SAFETY: a live walker and a live element.
    unsafe { walker.GetNextSiblingElement(element) }.expect("a next sibling")
}

/// Every sibling after `element` that a program finds.
fn on_by_program(element: &IUIAutomationElement) -> Vec<Id> {
    let mut b = Builder::new();
    let element = b.import_element(element);
    let found = b.new_array();
    let found = b.add_to_results(found);
    let at = b.new_null_element();
    let next = b.navigate(element, NavigationDirection::NextSibling);
    b.set(at, next);
    b.while_(
        |b| {
            let none = b.is_null(at);
            b.not(none)
        },
        |b| {
            b.array_append(found, at);
            let next = b.navigate(at, NavigationDirection::NextSibling);
            b.set(at, next);
        },
    );
    let found = run(b).get(found).expect("the siblings");
    (found.iter())
        .map(|value| {
            let Value::Element(element) = value else {
                panic!("{value:?}");
            };
            id(element.with_defaults())
        })
        .collect()
}

/// A program that walks a window's children finds what a call does, the title bar
/// and the child windows with it, until one of the child windows belongs to
/// another thread, as those of Windows 11's Notepad do. That one is null to the
/// program, which ends its walk with no error, so every child after it is missing
/// too; and from that one the program finds no parent. A call from where the walk
/// ended goes on from it. No program can take an element of each of the two windows.
#[expect(
    unsafe_code,
    clippy::multiple_unsafe_ops_per_block,
    reason = "raw window calls on live windows"
)]
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_program_ends_its_walk_at_a_child_window_of_another_thread() {
    let mut app = MockApp::start_group_box();
    let client = Uia::new().expect("a client");
    let host = isize::from(app.window());
    let window = client.window_live(host).expect("mockapp's window");
    let called = by_a_call(&client, &window);
    let program = by_program(&window);
    // The three child windows, then the title bar, all the program's too.
    assert_eq!(called.len(), 4, "{called:?}");
    assert_eq!(program.children, called);
    assert_eq!(program.last.as_ref(), called.last());

    let other = app.thread_window();
    let (child, parent) = (HWND(other as *mut _), HWND(host as *mut _));
    // SAFETY: two live windows of mockapp's.
    unsafe {
        let style = isize::try_from(WS_CHILD.0).expect("a style");
        SetWindowLongPtrW(child, GWL_STYLE, style);
        SetParent(child, Some(parent)).expect("the parent is set");
        let _ = ShowWindow(child, SW_SHOWNA);
    }
    let child = client.window_live(other).expect("the child window");
    let mut all = vec![id(&child)];
    all.extend(called.iter().cloned());
    assert_eq!(by_a_call(&client, &window), all);
    let program = by_program(&window);
    assert_eq!(program.children, Vec::<Id>::new());
    assert_eq!(program.last.as_ref(), called.last());
    assert_eq!(by_program(&child).parent, None);
    // Nor does it go on from that window; a call does, and a program from there.
    assert_eq!(on_by_program(&child), Vec::<Id>::new());
    let next = next_by_a_call(&client, &child);
    assert_eq!(id(&next), called[0]);
    assert_eq!(on_by_program(&next), called[1..]);

    let mut b = Builder::new();
    for element in [&window, &child] {
        let element = b.import_element(element);
        let name = b.property_or_default(element, UIA_NamePropertyId.0);
        b.add_to_results(name);
    }
    let Err(Error::Failed(failure)) = b.finish().execute() else {
        panic!("the run did not fail");
    };
    assert_eq!(failure.status, Status::ExecutionFailure);
    assert_eq!(failure.extended_error, E_UNEXPECTED);
    assert_eq!(failure.opcode, None, "no instruction failed");
}

/// A step up or on from an element that has gone in the middle of a run is null
/// with no error, as at an end of the tree, and only the step down fails: a walk
/// up must read its last element again to know that it reached the top.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_step_up_from_an_element_gone_in_a_run_is_null() {
    let mut app = MockApp::start_page();
    let page = Page::of(app.window());
    app.apply("disconnect news RangeGetText");
    let mut b = Builder::new();
    let text = text(&mut b, &page.document);
    let link = link(&mut b, &text);
    go(&mut b, &text);
    let found = b.new_array();
    let found = b.add_to_results(found);
    for direction in [
        NavigationDirection::Parent,
        NavigationDirection::NextSibling,
        NavigationDirection::FirstChild,
    ] {
        b.try_catch(
            |b| {
                let to = b.navigate(link, direction);
                b.array_append(found, to);
            },
            |b, status| b.array_append(found, status),
        );
    }
    let found = run(b).get(found).expect("the steps");
    assert!(
        matches!(found.as_slice(), [Value::Null, Value::Null, Value::Int(code)]
            if HRESULT(*code) == GONE),
        "{found:?}"
    );
}

/// The one call that lists an element's children answers none, with no error,
/// when one of them has gone but is still listed, where a step to each finds
/// those before it and then fails: a walk down cannot use that call.
#[expect(
    unsafe_code,
    clippy::multiple_unsafe_ops_per_block,
    reason = "raw COM calls on live elements"
)]
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn one_call_for_the_children_answers_none_when_one_has_gone() {
    let mut app = MockApp::start_page();
    let client = Uia::new().expect("a client");
    let paragraph = Page::of(app.window()).element("first");
    assert_eq!(by_a_call(&client, &paragraph).len(), 5);
    app.apply("disconnect news");
    assert_eq!(by_a_call(&client, &paragraph), Vec::<Id>::new());
    let walker = client.raw_view_walker().expect("a walker");
    // SAFETY: a live walker and live elements.
    unsafe {
        let read = walker.GetFirstChildElement(&paragraph).expect("a child");
        let news = walker.GetNextSiblingElement(&read).map(|news| id(&news));
        assert_eq!(news.expect_err("it has gone").code(), GONE);
    }
}
