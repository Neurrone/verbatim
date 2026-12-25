//! What a run does with an element that has gone: one that goes in its middle,
//! one in its answer, one among a range's children, and one gone before it
//! starts.

use verbatim_uia_rops::{Builder, Error, Reg, Status, Value, kind};
use windows::Win32::UI::Accessibility::UIA_NamePropertyId;
use windows::core::HRESULT;

use super::{GONE, Page, Text, all_text, go, link, range, run, span, text};
use crate::common::MockApp;
use crate::contract::is;

/// A read of an element that goes in the middle of a run, and how the run
/// goes on.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn an_element_gone_in_a_run_fails_its_next_read_alone() {
    let mut app = MockApp::start_page();
    let page = Page::of(app.window());
    app.apply("disconnect news RangeGetText");
    let mut b = Builder::new();
    let text = text(&mut b, &page.document);
    let link = link(&mut b, &text);
    let before = b.property_or_default(link, UIA_NamePropertyId.0);
    let before = b.add_to_results(before);
    go(&mut b, &text);
    let after = b.new_int(0);
    let after = b.add_to_results(after);
    b.try_catch(
        |b| {
            let _ = b.property_or_default(link, UIA_NamePropertyId.0);
        },
        |b, status| b.set(after, status),
    );
    let end = b.property_or_default(text.element, UIA_NamePropertyId.0);
    let end = b.add_to_results(end);
    let ran = run(b);
    assert!(matches!(ran.get(before), Ok(Value::String(name)) if is(&name, "the news")));
    assert_eq!(HRESULT(ran.get(after).expect("a status")), GONE);
    assert!(matches!(ran.get(end), Ok(Value::String(name)) if is(&name, "Probe page")));
}

/// Emits a run's answer of the link "the news", its cache filled before it
/// goes in the middle of the run.
fn answered_then_gone(b: &mut Builder, text: &Text) -> Reg<kind::Array> {
    let link = link(b, text);
    let request = b.new_cache_request();
    b.cache_request_add_property(request, UIA_NamePropertyId.0);
    b.populate_cache(link, request);
    let found = b.new_array();
    let found = b.add_to_results(found);
    b.array_append(found, link);
    go(b, text);
    found
}

/// A run whose answer holds an element that is gone when the run ends fails
/// whole, though its cache was filled before, and answers nothing. One that
/// reads each element it answers again at its end, and puts null in the
/// place of one gone, answers.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_gone_element_in_a_runs_answer_fails_the_run_unless_replaced() {
    for replaced in [false, true] {
        let mut app = MockApp::start_page();
        let page = Page::of(app.window());
        app.apply("disconnect news RangeGetText");
        let mut b = Builder::new();
        let text = text(&mut b, &page.document);
        let name = b.property_or_default(text.element, UIA_NamePropertyId.0);
        let name = b.add_to_results(name);
        let found = answered_then_gone(&mut b, &text);
        if replaced {
            let first = b.uint(0);
            let link = b.array_get_at(found, first).assume::<kind::Element>();
            b.try_catch(
                |b| {
                    let _ = b.property_or_default(link, UIA_NamePropertyId.0);
                },
                |b, _| {
                    let none = b.new_null();
                    b.array_set_at(found, first, none);
                },
            );
            let found = run(b).get(found).expect("the answer");
            assert!(matches!(found.as_slice(), [Value::Null]), "{found:?}");
        } else {
            let Err(Error::Failed(failure)) = b.finish().execute() else {
                panic!("the run did not fail");
            };
            assert_eq!(failure.status, Status::ExecutionFailure);
            assert_eq!(failure.extended_error, GONE);
            assert_eq!(failure.opcode, None, "no instruction failed");
            assert!(failure.partial.get(name).is_err(), "nothing is answered");
        }
    }
}

/// The children of a range cannot be read while one of them is gone but
/// still listed, as an element an application closed just before is: the
/// whole instruction fails, as a plain call does, and caught, the run goes
/// on without the range's other children.
#[expect(
    unsafe_code,
    clippy::multiple_unsafe_ops_per_block,
    reason = "raw COM calls on live elements"
)]
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_gone_child_fails_the_read_of_a_ranges_children() {
    let mut app = MockApp::start_page();
    let page = Page::of(app.window());
    let mut b = Builder::new();
    let whole = text(&mut b, &page.document);
    let part = range(&mut b, &whole, span("the news and \n\u{fffc}"));
    b.add_to_results(part);
    let part = run(b).get(part).expect("the range").expect("not null");
    // SAFETY: a live range.
    let live = unsafe { part.GetChildren().and_then(|children| children.Length()) };
    assert_eq!(live.expect("its children"), 2);
    app.apply("disconnect news");
    // SAFETY: a live range.
    let called = unsafe { part.GetChildren() };
    assert_eq!(called.expect_err("one is gone").code(), GONE);
    let mut b = Builder::new();
    let part = b.import_text_range(&part);
    let caught = b.new_int(0);
    let caught = b.add_to_results(caught);
    b.try_catch(
        |b| {
            let _ = b.text_range_get_children(part);
        },
        |b, status| b.set(caught, status),
    );
    let words = all_text(&mut b, part);
    let words = b.add_to_results(words);
    let ran = run(b);
    assert_eq!(HRESULT(ran.get(caught).expect("a status")), GONE);
    assert_eq!(ran.get(words).expect("its text"), "the news and \n\u{fffc}");
}

/// An element already gone when a program takes it is imported, and the run
/// then fails before its first instruction, with nothing answered, so no
/// `try_catch` in the program catches it, whether the program reads the
/// element or not.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn an_element_gone_before_a_run_fails_it_at_its_start() {
    let mut app = MockApp::start_page();
    let page = Page::of(app.window());
    let news = page.element("news");
    app.apply("disconnect news");
    for reads in [false, true] {
        let mut b = Builder::new();
        let document = b.import_element(&page.document);
        let element = b.import_element(&news);
        let name = b.property_or_default(document, UIA_NamePropertyId.0);
        let name = b.add_to_results(name);
        if reads {
            b.try_catch(
                |b| {
                    let _ = b.property_or_default(element, UIA_NamePropertyId.0);
                },
                |_, _| {},
            );
        }
        let result = b.finish().execute();
        println!("RESULT reads {reads}: {result:?}");
        let Err(Error::Failed(failure)) = result else {
            panic!("the run did not fail");
        };
        assert_eq!(failure.status, Status::ExecutionFailure);
        assert_eq!(failure.extended_error, GONE);
        assert_eq!(failure.opcode, None, "no instruction failed");
        assert!(failure.partial.get(name).is_err(), "nothing is answered");
    }
}
