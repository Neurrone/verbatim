//! How UI Automation runs what a program that reads text with its controls
//! and formatting is made of (`books/dev/src/explanation/design/text-with-formatting.md`,
//! "The remote program"): one part a test, each a small program run in
//! mockapp over the page of `fixtures/page.json`, whose elements follow Edge's
//! (`crates/mockapp/src/uia/text.rs`); and that lines asked past a text's last
//! end with it, both ways.

mod alone;
mod defaults;
mod element_properties;
mod faults;
mod fields;
mod gone;
mod held;
mod recorded;
mod walks;

use std::sync::mpsc;

use verbatim_model::{TextUnit, WindowHandle};
use verbatim_protocol::peer::batch::{Done, Op, Point, ReadText, ReaderChunk, StepOutcome};
use verbatim_reader_live::elements::Elements;
use verbatim_uia::{ById, CachedRead, Uia};
use verbatim_uia_rops::{
    Builder, Comparison, Error, Outcome, Reg, Status, TypeTest, Value, counting, kind,
};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start,
    TextUnit_Character, TreeScope_Descendants, UIA_AutomationIdPropertyId,
    UIA_E_ELEMENTNOTAVAILABLE, UIA_FontWeightAttributeId, UIA_NamePropertyId, UIA_PROPERTY_ID,
    UIA_StrikethroughStyleAttributeId,
};
use windows::core::{BSTR, HRESULT};

use super::check;
use crate::common::{MockApp, WAIT};

/// The page's text (`fixtures/page.json`).
pub(super) const TEXT: &str =
    "Read the news and \n\u{fffc}\n today.\n• Fruit\n◦ Apple\n◦ Pear\n• Bread\nEnd bold link";

/// `UIA_E_ELEMENTNOTAVAILABLE`, how a call on a gone element fails.
pub(super) const GONE: HRESULT = HRESULT(UIA_E_ELEMENTNOTAVAILABLE.cast_signed());

/// `property` as the cache of `element`, one a program answered, holds it, or the
/// code its read fails with.
fn cached(element: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> Result<VARIANT, HRESULT> {
    let read = ById::delivered(element.clone(), &[property.0]).cached_or_default(property.0);
    read.map_err(|failed| {
        let CachedRead::Failed(error) = failed else {
            panic!("{property:?} was asked: {failed:?}");
        };
        HRESULT(error.code().expect("a failed call's code"))
    })
}

/// mockapp's page, looked up by a client of this thread's.
pub(super) struct Page {
    client: Uia,
    window: IUIAutomationElement,
    pub(super) document: IUIAutomationElement,
}

impl Page {
    pub(super) fn of(window: WindowHandle) -> Self {
        let client = Uia::new().expect("a client");
        let window = client
            .window_live(isize::from(window))
            .expect("mockapp's window");
        let document = find(&client, &window, (UIA_AutomationIdPropertyId, "page"));
        Self {
            client,
            window,
            document,
        }
    }

    /// The element in the text whose fixture id is `id`.
    pub(super) fn element(&self, id: &str) -> IUIAutomationElement {
        find(&self.client, &self.window, (UIA_AutomationIdPropertyId, id))
    }
}

/// The element below `window` whose text property `by` is `id`, in any view.
#[expect(
    unsafe_code,
    clippy::multiple_unsafe_ops_per_block,
    reason = "raw COM calls on a live client"
)]
pub(super) fn find(
    client: &Uia,
    window: &IUIAutomationElement,
    (by, id): (UIA_PROPERTY_ID, &str),
) -> IUIAutomationElement {
    let client = client.client();
    // SAFETY: live interfaces, and a condition and a request made here.
    unsafe {
        let named = client
            .CreatePropertyCondition(by, &VARIANT::from(BSTR::from(id)))
            .expect("a condition");
        let raw = client.CreateCacheRequest().expect("a request");
        raw.SetTreeFilter(&client.RawViewCondition().expect("the raw view"))
            .expect("the request takes the raw view");
        window
            .FindFirstBuildCache(TreeScope_Descendants, &named, &raw)
            .unwrap_or_else(|error| panic!("{id} is not found: {error}"))
    }
}

/// An element's runtime id by a plain call.
#[expect(
    unsafe_code,
    clippy::multiple_unsafe_ops_per_block,
    reason = "raw COM calls on a live element"
)]
pub(super) fn runtime_id(element: &IUIAutomationElement) -> Vec<i32> {
    use windows::Win32::System::Ole::{SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetUBound};
    // SAFETY: a live element, and the `VT_I4` vector it answers, which is
    // owned here and read within its bounds.
    unsafe {
        let array = element.GetRuntimeId().expect("a runtime id");
        let last = SafeArrayGetUBound(array, 1).expect("its bound");
        let id = (0..=last)
            .map(|at| {
                let mut item = 0_i32;
                SafeArrayGetElement(array, &raw const at, (&raw mut item).cast()).expect("an item");
                item
            })
            .collect();
        SafeArrayDestroy(array).expect("the array is freed");
        id
    }
}

/// What a program is built with: its text pattern and its whole text.
pub(super) struct Text {
    pub(super) element: Reg<kind::Element>,
    pub(super) pattern: Reg<kind::TextPattern>,
    whole: Reg<kind::TextRange>,
}

/// Begins a program with the page's text.
pub(super) fn text(b: &mut Builder, document: &IUIAutomationElement) -> Text {
    let element = b.import_element(document);
    let pattern = b.get_text_pattern(element, false);
    let whole = b.text_pattern_get_document_range(pattern);
    Text {
        element,
        pattern,
        whole,
    }
}

/// Where `part` starts and ends in the page's text, in UTF-16 offsets.
pub(super) fn span(part: &str) -> (i32, i32) {
    let at = TEXT.find(part).expect("a part of the page's text");
    let start = TEXT[..at].encode_utf16().count();
    let end = start + part.encode_utf16().count();
    (
        i32::try_from(start).expect("a short text"),
        i32::try_from(end).expect("a short text"),
    )
}

/// The range of the page's text from `start` to `end`.
pub(super) fn range(
    b: &mut Builder,
    text: &Text,
    (start, end): (i32, i32),
) -> Reg<kind::TextRange> {
    let range = b.text_range_clone(text.whole);
    let first = b.int(TextPatternRangeEndpoint_Start.0);
    let last = b.int(TextPatternRangeEndpoint_End.0);
    let unit = b.int(TextUnit_Character.0);
    b.text_range_move_endpoint_by_range(range, last, text.whole, first);
    let end = b.int(end);
    let _ = b.text_range_move_endpoint_by_unit(range, last, unit, end);
    let start = b.int(start);
    let _ = b.text_range_move_endpoint_by_unit(range, first, unit, start);
    range
}

fn all_text(b: &mut Builder, range: Reg<kind::TextRange>) -> Reg<kind::Str> {
    let all = b.int(-1);
    b.text_range_get_text(range, all)
}

pub(super) fn run(b: Builder) -> Outcome {
    b.finish()
        .execute()
        .unwrap_or_else(|error| panic!("the program failed: {error:?}"))
}

/// Runs a program that must fail in its run: its status, the failure's
/// code, and the instruction it stopped at.
fn failure(b: Builder) -> (Status, HRESULT, String) {
    match b.finish().execute() {
        Err(Error::Failed(failure)) => (
            failure.status,
            failure.extended_error,
            format!("{:?}", failure.opcode),
        ),
        other => panic!("the program gave {other:?}, not a failed run"),
    }
}

fn strings(values: &[Value]) -> Vec<String> {
    values
        .iter()
        .map(|value| {
            let Value::String(text) = value else {
                panic!("{value:?} is no string");
            };
            String::from_utf16_lossy(text)
        })
        .collect()
}

/// Emits a loop over `array`, `body` given each item.
fn each(b: &mut Builder, array: Reg<kind::Array>, body: impl FnOnce(&mut Builder, Reg<kind::Any>)) {
    let index = b.new_uint(0);
    let size = b.array_size(array);
    b.while_(
        |b| b.compare(index, size, Comparison::LessThan),
        |b| {
            let item = b.array_get_at(array, index);
            body(b, item);
            let one = b.uint(1);
            b.add_assign(index, one);
        },
    );
}

/// An element outside the text has no range: the instruction fails, which
/// ends a run that does not catch it, and one that does goes on, given the
/// failure's code, with the operation's status good again, inside a loop
/// too.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_caught_failure_lets_the_run_go_on() {
    let app = MockApp::start_page();
    let page = Page::of(app.window());
    let mut b = Builder::new();
    let within = text(&mut b, &page.document);
    let window = b.import_element(&page.window);
    let _ = b.text_pattern_range_from_child(within.pattern, window);
    let (status, code, opcode) = failure(b);
    println!("RESULT uncaught: {status:?} {code:?} at {opcode}");
    assert_eq!(status, Status::UnhandledException);
    assert_eq!(opcode, "Some(TextPatternRangeFromChild)");

    let mut b = Builder::new();
    let text = text(&mut b, &page.document);
    let window = b.import_element(&page.window);
    let news = b.import_element(&page.element("news"));
    let children = b.new_array();
    for child in [news, window, news] {
        b.array_append(children, child);
    }
    let read = b.new_array();
    let read = b.add_to_results(read);
    each(&mut b, children, |b, child| {
        b.try_catch(
            |b| {
                let range = b.text_pattern_range_from_child(text.pattern, child.assume());
                let words = all_text(b, range);
                b.array_append(read, words);
            },
            |b, status| b.array_append(read, status),
        );
    });
    let status = b.get_operation_status();
    b.array_append(read, status);
    let read = run(b).get(read).expect("what was read");
    let [
        Value::String(first),
        Value::Int(caught),
        Value::String(last),
        Value::Int(after),
    ] = read.as_slice()
    else {
        panic!("{read:?}");
    };
    assert!(super::is(first, "the news") && super::is(last, "the news"));
    assert_eq!(
        HRESULT(*caught),
        code,
        "the code the uncaught run ended with"
    );
    assert_eq!(*after, 0, "the operation's status after the loop");
}

/// The instructions of each pass of a loop are counted, on which every test of a
/// limit rests. The loop goes on from its condition at a `continue` and leaves at a
/// `break`, counted or not.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn the_passes_of_a_loop_are_counted() {
    let app = MockApp::start_page();
    let page = Page::of(app.window());
    let mut b = Builder::new();
    let _ = text(&mut b, &page.document);
    let written = b.new_array();
    let written = b.add_to_results(written);
    let count = b.new_int(0);
    b.while_(
        |b| {
            let end = b.int(100);
            b.compare(count, end, Comparison::LessThan)
        },
        |b| {
            let one = b.int(1);
            b.add_assign(count, one);
            let two = b.int(2);
            let skipped = b.equal(count, two);
            b.if_(skipped, |b| b.continue_loop());
            let five = b.int(5);
            let over = b.equal(count, five);
            b.if_(over, |b| b.break_loop());
            let copy = b.new_int(0);
            b.set(copy, count);
            b.array_append(written, copy);
        },
    );
    let program = b.finish();
    counting::start();
    let counted = program.execute();
    let executed = counting::stop();
    println!("RESULT executed {executed:?} of {}", program.len());
    for ran in [program.execute(), counted] {
        let written = ran.expect("the run").get(written).expect("the array");
        assert!(
            matches!(&written[..], [Value::Int(1), Value::Int(3), Value::Int(4)]),
            "{written:?}"
        );
    }
    let [Some(executed)] = executed[..] else {
        panic!("{executed:?}");
    };
    let length = u32::try_from(program.len()).expect("a short program");
    assert!(executed > length, "{executed} of {length}");
}

/// What a range of the page's text is in, and its children, as Edge answers
/// them: a range that starts inside a link and goes on past it returns that
/// link, on which the joining of two runs rests, as does one that ends
/// inside it; a range within the link has the link around it instead, and
/// no child; and a child a range only meets at an edge is among them, so a
/// range of plain text ending where a link starts is in the paragraph, with
/// the link as its child. An empty range at an edge of a link is in it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_range_that_starts_inside_a_link_returns_the_link() {
    let app = MockApp::start_page();
    let page = Page::of(app.window());
    for (part, around, inside) in [
        (
            "e news and \n\u{fffc}",
            "first",
            &["the news", "a red square"][..],
        ),
        ("Read the ne", "first", &["the news"]),
        ("Read ", "first", &["the news"]),
        ("Read", "read", &[]),
        ("e news", "news", &[]),
        ("the news", "news", &[]),
        (
            " and \n\u{fffc}\n today.",
            "first",
            &["the news", "a red square"],
        ),
        ("and \n\u{fffc}\n today.", "first", &["a red square"]),
        ("End bo", "last", &["bold link"]),
        ("ld link", "bold", &[]),
        ("• Fruit\n◦ Apple", "fruit", &[""]),
        (
            "• Fruit\n◦ Apple\n◦ Pear\n• Bread",
            "list",
            &["Fruit◦ Apple◦ Pear", "Bread"],
        ),
        // Its paragraphs are out of the control view, so their links are
        // not the document's children.
        (TEXT, "page", &[""]),
    ] {
        assert_around(&page, part, span(part), around, inside);
    }
    let (start, end) = span("the news");
    assert_around(&page, "at the link's start", (start, start), "news", &[]);
    assert_around(&page, "at the link's end", (end, end), "news", &[]);
}

/// That the element around `at` of the page's text is `around`, by its
/// automation id, and that its children are `inside`, by their names.
fn assert_around(page: &Page, part: &str, at: (i32, i32), around: &str, inside: &[&str]) {
    let mut b = Builder::new();
    let text = text(&mut b, &page.document);
    let part_range = range(&mut b, &text, at);
    let enclosing = b.text_range_get_enclosing_element(part_range);
    let id = b
        .property_or_default(enclosing, UIA_AutomationIdPropertyId.0)
        .assume::<kind::Str>();
    let id = b.add_to_results(id);
    let children = b.text_range_get_children(part_range);
    let names = b.new_array();
    let names = b.add_to_results(names);
    each(&mut b, children, |b, child| {
        let name = b.property_or_default(child.assume(), UIA_NamePropertyId.0);
        b.array_append(names, name);
    });
    let ran = run(b);
    assert_eq!(ran.get(id).expect("an id"), around, "{part:?}");
    assert_eq!(strings(&ran.get(names).expect("names")), inside, "{part:?}");
}

/// An attribute with several values over a range is the mixed value inside a
/// program, one with a single value is that value, and one the provider lacks
/// is the not supported value, each told by its own test.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_mixed_value_is_told_from_a_single_one() {
    let app = MockApp::start_page();
    let page = Page::of(app.window());
    for (part, attribute, expected) in [
        ("bold link", UIA_FontWeightAttributeId, (true, false, false)),
        ("bold", UIA_FontWeightAttributeId, (false, false, true)),
        (
            "bold",
            UIA_StrikethroughStyleAttributeId,
            (false, true, false),
        ),
    ] {
        let mut b = Builder::new();
        let text = text(&mut b, &page.document);
        let part_range = range(&mut b, &text, span(part));
        let attribute = b.int(attribute.0);
        let value = b.text_range_get_attribute_value(part_range, attribute);
        let [mixed, lacking, whole] = [
            TypeTest::MixedAttribute,
            TypeTest::NotSupported,
            TypeTest::Int,
        ]
        .map(|test| {
            let is = b.is(test, value);
            b.add_to_results(is)
        });
        let ran = run(b);
        let told = [mixed, lacking, whole].map(|told| ran.get(told).expect("an answer"));
        assert_eq!((told[0], told[1], told[2]), expected, "{part:?}");
    }
}

/// Emits the product's answer of `elements` ([`Elements`]), what `between` emits run
/// after the fill of their caches with `ids` and before their last read: the list of
/// them, and what each lacks.
pub(super) fn answer(
    b: &mut Builder,
    elements: &[Reg<kind::Element>],
    ids: &[UiaPropertyId],
    between: impl FnOnce(&mut Builder),
) -> [Reg<kind::Array>; 2] {
    let product = Elements::new(b, ids);
    let [found, lacks, read_only] = [(); 3].map(|()| {
        let list = b.new_array();
        b.add_to_results(list)
    });
    for element in elements {
        product.fill(b, *element);
        b.array_append(found, *element);
    }
    between(b);
    product.read_again(b, found, lacks, read_only);
    [found, lacks]
}

/// Emits the `GetText` that a `disconnect <id> RangeGetText` waits for.
pub(super) fn go(b: &mut Builder, text: &Text) {
    let _ = all_text(b, text.whole);
}

/// Emits a read of the link "the news" as a child of its line.
pub(super) fn link(b: &mut Builder, text: &Text) -> Reg<kind::Element> {
    let part = range(b, text, span("the news and"));
    let children = b.text_range_get_children(part);
    let first = b.uint(0);
    b.array_get_at(children, first).assume()
}

/// A program runs as one piece of the application's window thread's work:
/// a message that has waited for the thread since the run's first provider
/// call is taken only once the run has ended, so no message of the
/// application's own takes an element away in the middle of one.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
#[expect(unsafe_code, reason = "a raw COM call on a live element")]
fn a_run_is_not_interrupted_by_the_windows_messages() {
    let mut app = MockApp::start_page();
    let window = app.window();
    let (built, ready) = mpsc::channel();
    let (go, holding) = mpsc::channel::<()>();
    std::thread::scope(|threads| {
        threads.spawn(move || {
            let page = Page::of(window);
            let news = page.element("news");
            let mut b = Builder::new();
            let _ = text(&mut b, &page.document);
            let link = b.import_element(&news);
            let mut name = b.new_null();
            for _ in 0..20 {
                name = b.property_or_default(link, UIA_NamePropertyId.0);
            }
            b.add_to_results(name);
            built.send(()).expect("the test waits");
            holding.recv_timeout(WAIT).expect("the next call is held");
            let read = run(b).get(name);
            assert!(
                matches!(&read, Ok(Value::String(name)) if super::is(name, "the news")),
                "{read:?}"
            );
            // SAFETY: a live interface, whose element is gone by now.
            let after = unsafe { news.CurrentName() };
            assert_eq!(after.expect_err("it is gone").code(), GONE);
        });
        ready.recv_timeout(WAIT).expect("the program is built");
        app.hold();
        go.send(()).expect("the program waits");
        println!("RESULT held {}", app.held());
        app.release_then("disconnect news");
    });
}

/// More lines asked than a text has, whose provider says that a point moved
/// from the last one though the line there is the same: each line once, the
/// last known to be. A line of a picture alone is one, an empty last line too,
/// and an empty text is one empty line.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn more_lines_than_a_text_has_end_with_it() {
    for (fixture, expected) in [
        (
            "last_line_whole.json",
            &["alpha\n", "\u{fffc}\n", "beta"][..],
        ),
        ("last_line_empty.json", &["alpha\n", ""]),
        ("empty_text.json", &[""]),
    ] {
        let app = MockApp::start_ending(fixture);
        let outcomes = check(&app, |node| {
            let lines = ReadText {
                subject: node(),
                at: Point::Start,
                movement: None,
                unit: TextUnit::Line,
                count: 5,
                whole: false,
                trim: false,
                char_offset: false,
            };
            vec![Op::from(lines)]
        });
        let [StepOutcome::Done(Done::ReadText(read))] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        let texts: Vec<_> = read.chunks.iter().map(ReaderChunk::text).collect();
        assert_eq!(texts, expected, "{fixture}");
        let lasts: Vec<_> = read.chunks.iter().map(ReaderChunk::last).collect();
        let (last, before) = lasts.split_last().expect("a line");
        assert!(*last && !before.contains(&true), "{fixture}: {lasts:?}");
    }
}
