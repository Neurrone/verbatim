//! What a run does with an element that has gone: one in its answer, and one
//! among a range's children. One gone before it starts is
//! `a_header_gone_between_two_programs_fails_the_second`'s.

use verbatim_reader_live::elements::Elements;
use verbatim_uia::variant_string;
use verbatim_uia_rops::{Builder, Error, Status, Value};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use windows::Win32::UI::Accessibility::UIA_NamePropertyId;
use windows::core::HRESULT;

use super::{GONE, Page, all_text, answer, cached, go, link, range, run, span, text};
use crate::common::MockApp;

/// A run whose answer holds an element that is gone when the run ends fails
/// whole, though its cache was filled before, and answers nothing. The product's
/// last read of each element it answers ([`answer`]) puts null in the place of the
/// one that has gone, and the run answers, with the element after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_gone_element_in_a_runs_answer_fails_the_run_unless_replaced() {
    for replaced in [false, true] {
        let mut app = MockApp::start_page();
        let page = Page::of(app.window());
        app.apply("disconnect news RangeGetText");
        let mut b = Builder::new();
        let text = text(&mut b, &page.document);
        let link = link(&mut b, &text);
        let name = [UiaPropertyId(UIA_NamePropertyId.0)];
        if replaced {
            let both = [link, text.element];
            let [found, _] = answer(&mut b, &both, &name, |b| go(b, &text));
            let found = run(b).get(found).expect("the answer");
            let [Value::Null, Value::Element(page)] = found.as_slice() else {
                panic!("{found:?}");
            };
            let name = cached(page.with_defaults(), UIA_NamePropertyId).expect("its name");
            assert_eq!(variant_string(&name).as_deref(), Some("Probe page"));
        } else {
            let elements = Elements::new(&mut b, &name);
            let found = b.new_array();
            let found = b.add_to_results(found);
            elements.fill(&mut b, link);
            b.array_append(found, link);
            let length = b.array_size(found);
            let length = b.add_to_results(length);
            go(&mut b, &text);
            let Err(Error::Failed(failure)) = b.finish().execute() else {
                panic!("the run did not fail");
            };
            assert_eq!(failure.status, Status::ExecutionFailure);
            assert_eq!(failure.extended_error, GONE);
            assert_eq!(failure.opcode, None, "no instruction failed");
            assert!(failure.partial.get(length).is_err(), "nothing is answered");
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
