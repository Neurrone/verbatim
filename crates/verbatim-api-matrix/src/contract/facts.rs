//! How UI Automation runs what a program that reads text with its controls
//! and formatting is made of (`docs/design/rewrite/text-with-formatting.md`,
//! "The remote program"): one part a test, each a small program run in
//! mockapp over the page of `fixtures/page.json`, whose elements follow Edge's
//! (`crates/mockapp/src/uia/text.rs`); and that lines asked past a text's last
//! end with it, both ways.

mod alone;
mod defaults;
mod element_properties;
mod fields;
mod recorded;
mod walks;

use std::sync::mpsc;

use verbatim_model::{TextUnit, WindowHandle};
use verbatim_protocol::peer::batch::{Done, Op, Point, ReadText, ReaderChunk, StepOutcome};
use verbatim_uia::Uia;
use verbatim_uia_rops::{
    Builder, Comparison, Error, NavigationDirection, Outcome, Reg, Status, TypeTest, Value,
    counting, kind,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationTextPattern, TextPatternRangeEndpoint_End,
    TextPatternRangeEndpoint_Start, TextUnit_Character, TreeScope_Descendants,
    UIA_AutomationIdPropertyId, UIA_E_ELEMENTNOTAVAILABLE, UIA_FontWeightAttributeId,
    UIA_NamePropertyId, UIA_PROPERTY_ID, UIA_RuntimeIdPropertyId,
    UIA_StrikethroughStyleAttributeId, UIA_TextPatternId,
};
use windows::core::{BSTR, HRESULT};

use super::check;
use crate::common::{MockApp, WAIT};

/// The page's text (`fixtures/page.json`).
pub(super) const TEXT: &str =
    "Read the news and \n\u{fffc}\n today.\n• Fruit\n◦ Apple\n◦ Pear\n• Bread\nEnd bold link";

/// `UIA_E_ELEMENTNOTAVAILABLE`, how a call on a gone element fails.
pub(super) const GONE: HRESULT = HRESULT(UIA_E_ELEMENTNOTAVAILABLE.cast_signed());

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

/// `RangeFromChild`, `(10014 << 10) | 4`: the range of an element in the
/// text, the text a plain call gives it, and of the text's own element the
/// whole text.
#[expect(
    unsafe_code,
    clippy::multiple_unsafe_ops_per_block,
    reason = "raw COM calls on live elements"
)]
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_childs_range_is_read_in_a_program() {
    let app = MockApp::start_page();
    let page = Page::of(app.window());
    // SAFETY: a live element, which has the pattern.
    let pattern: IUIAutomationTextPattern =
        unsafe { page.document.GetCurrentPatternAs(UIA_TextPatternId) }.expect("a text pattern");
    for (id, expected) in [
        ("news", "the news"),
        ("picture", "\u{fffc}"),
        ("inner", "◦ Apple\n◦ Pear"),
        ("pear", "◦ Pear"),
        ("bold", "bold link"),
        ("page", TEXT),
    ] {
        let child = page.element(id);
        let mut b = Builder::new();
        let text = text(&mut b, &page.document);
        let element = b.import_element(&child);
        let range = b.text_pattern_range_from_child(text.pattern, element);
        let read = all_text(&mut b, range);
        b.add_to_results(read);
        assert_eq!(run(b).get(read).expect("its text"), expected, "{id}");
        // SAFETY: a live pattern, and an element of its application's.
        let called = unsafe {
            pattern
                .RangeFromChild(&child)
                .and_then(|range| range.GetText(-1))
        };
        assert_eq!(called.expect("a call's text"), expected, "{id} by calls");
    }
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

/// Emits whether two runtime ids are the same, and whether the first is over
/// `cap` items long, which leaves them uncompared. They are compared as the
/// design does, by length and then from the last item, where the ids of one
/// application differ.
fn same_id(
    b: &mut Builder,
    one: Reg<kind::Array>,
    other: Reg<kind::Array>,
    cap: u32,
) -> (Reg<kind::Bool>, Reg<kind::Bool>) {
    let same = b.new_bool(false);
    let over = b.new_bool(false);
    let left = b.new_uint(0);
    let size = b.array_size(one);
    b.set(left, size);
    let cap = b.uint(cap);
    let long = b.compare(size, cap, Comparison::GreaterThan);
    let other_size = b.array_size(other);
    let as_long = b.equal(size, other_size);
    b.if_else(
        long,
        |b| {
            let yes = b.bool(true);
            b.set(over, yes);
        },
        |b| {
            b.set(same, as_long);
            b.while_(
                |b| {
                    let zero = b.uint(0);
                    let more = b.compare(left, zero, Comparison::GreaterThan);
                    b.and(same, more)
                },
                |b| {
                    let one_less = b.uint(1);
                    b.subtract_assign(left, one_less);
                    let mine = b.array_get_at(one, left).assume::<kind::Int>();
                    let theirs = b.array_get_at(other, left).assume::<kind::Int>();
                    let equal = b.equal(mine, theirs);
                    b.set(same, equal);
                },
            );
        },
    );
    (same, over)
}

/// A runtime id is read inside a program as an array of its items, the id a
/// plain call gives, and compared item by item: the same for one element
/// reached two ways, different for two elements, and one over the cap of
/// items is found out.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn runtime_ids_are_read_and_compared_in_a_program() {
    let app = MockApp::start_page();
    let page = Page::of(app.window());
    let news = page.element("news");
    let mut b = Builder::new();
    let text = text(&mut b, &page.document);
    let inside = range(&mut b, &text, span("news"));
    let imported = b.import_element(&news);
    let reached = b.text_range_get_enclosing_element(inside);
    let [document, imported, reached] = [text.element, imported, reached].map(|element| {
        let id = b.property_or_default(element, UIA_RuntimeIdPropertyId.0);
        b.add_to_results(id)
    });
    let array = b.is(TypeTest::Array, imported);
    b.add_to_results(array);
    let mut answers = Vec::new();
    for (one, other, cap) in [
        (imported, reached, 16),
        (document, reached, 16),
        (imported, reached, 3),
    ] {
        let (same, over) = same_id(&mut b, one.assume(), other.assume(), cap);
        b.add_to_results(same);
        b.add_to_results(over);
        answers.push((same, over));
    }
    let ran = run(b);
    let items = |id: Reg<kind::Any>| -> Vec<i32> {
        let id = ran.get(id).expect("an id");
        let Value::Array(items) = &id else {
            panic!("{id:?} is no array");
        };
        let items = items.iter().map(|item| {
            let Value::Int(item) = item else {
                panic!("{item:?} is no item");
            };
            *item
        });
        items.collect()
    };
    println!(
        "RESULT ids of {} and {} items, {:?}",
        items(document).len(),
        items(imported).len(),
        ran.get(imported)
    );
    assert!(ran.get(array).expect("its type"), "an array in the program");
    assert_eq!(items(imported), runtime_id(&news));
    assert_eq!(items(document), runtime_id(&page.document));
    let answers: Vec<(bool, bool)> = answers
        .into_iter()
        .map(|(same, over)| {
            (
                ran.get(same).expect("an answer"),
                ran.get(over).expect("an answer"),
            )
        })
        .collect();
    assert_eq!(answers, [(true, false), (false, false), (false, true)]);
}

/// An array of children kept inside another array is read back from it, and
/// is the same array: what is changed in the one read back is changed in the
/// outer one's. It is answered as an array inside an array.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn an_array_of_children_is_kept_inside_another() {
    let app = MockApp::start_page();
    let page = Page::of(app.window());
    let mut b = Builder::new();
    let text = text(&mut b, &page.document);
    let stack = b.new_array();
    let stack = b.add_to_results(stack);
    for part in [
        "Read the news and \n\u{fffc}",
        "• Fruit\n◦ Apple\n◦ Pear\n• Bread",
    ] {
        let part = range(&mut b, &text, span(part));
        let children = b.text_range_get_children(part);
        b.array_append(stack, children);
    }
    let zero = b.uint(0);
    let one = b.uint(1);
    let kept = b.array_get_at(stack, zero).assume::<kind::Array>();
    let size = b.array_size(kept);
    let size = b.add_to_results(size);
    let second = b.array_get_at(kept, one).assume::<kind::Element>();
    let name = b
        .property_or_default(second, UIA_NamePropertyId.0)
        .assume::<kind::Str>();
    let name = b.add_to_results(name);
    let _ = b.array_remove_at(kept, zero);
    let again = b.array_get_at(stack, zero).assume::<kind::Array>();
    let left = b.array_size(again);
    let left = b.add_to_results(left);
    let ran = run(b);
    assert_eq!(ran.get(size).expect("its size"), 2);
    assert_eq!(ran.get(name).expect("a name"), "a red square");
    assert_eq!(
        ran.get(left).expect("its size after"),
        1,
        "one array, not a copy"
    );
    let lengths: Vec<usize> = ran
        .get(stack)
        .expect("the outer array")
        .iter()
        .map(|inner| {
            let Value::Array(items) = inner else {
                panic!("{inner:?} is no array");
            };
            assert!(items.iter().all(|item| matches!(item, Value::Element(_))));
            items.len()
        })
        .collect();
    assert_eq!(lengths, [1, 2]);
}

/// Elements answered in an array carry the cache the program filled: their
/// names are read from it once the application has ended, when no call can
/// reach them.
#[expect(
    unsafe_code,
    clippy::multiple_unsafe_ops_per_block,
    reason = "raw COM calls on live elements"
)]
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn elements_answered_in_an_array_keep_the_cache_the_program_filled() {
    let app = MockApp::start_page();
    let page = Page::of(app.window());
    let mut b = Builder::new();
    let text = text(&mut b, &page.document);
    let part = range(&mut b, &text, span("the news and \n\u{fffc}"));
    let children = b.text_range_get_children(part);
    let request = b.new_cache_request();
    b.cache_request_add_property(request, UIA_NamePropertyId.0);
    b.cache_request_add_property(request, UIA_RuntimeIdPropertyId.0);
    let found = b.new_array();
    let found = b.add_to_results(found);
    each(&mut b, children, |b, child| {
        let child = child.assume::<kind::Element>();
        b.populate_cache(child, request);
        b.array_append(found, child);
    });
    let found = run(b).get(found).expect("the elements");
    app.quit();
    let names: Vec<String> = found
        .iter()
        .map(|found| {
            let Value::Element(element) = found else {
                panic!("{found:?} is no element");
            };
            let element = element.with_defaults();
            // SAFETY: an element, read from its own cache.
            unsafe {
                assert!(element.CurrentName().is_err(), "the application has ended");
                element.CachedName()
            }
            .expect("a cached name")
            .to_string()
        })
        .collect();
    assert_eq!(names, ["the news", "a red square"]);
}

/// A loop goes on from its condition at a `continue`, leaves at a `break`,
/// and writes, replaces and removes the items of an array. The instructions
/// of each of its passes are counted.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_loop_continues_breaks_and_writes_an_array() {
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
    let first = b.uint(0);
    let replaced = b.string("one");
    b.array_set_at(written, first, replaced);
    let second = b.uint(1);
    let removed = b.array_remove_at(written, second);
    let removed = b.add_to_results(removed);
    let program = b.finish();
    counting::start();
    let counted = program.execute();
    let executed = counting::stop();
    println!("RESULT executed {executed:?} of {}", program.len());
    for ran in [program.execute(), counted] {
        let ran = ran.expect("the run");
        let written = ran.get(written).expect("the array");
        assert!(
            matches!(&written[..], [Value::String(one), Value::Int(4)] if super::is(one, "one")),
            "{written:?}"
        );
        assert!(matches!(ran.get(removed), Ok(Value::Int(3))));
    }
    let [Some(executed)] = executed[..] else {
        panic!("{executed:?}");
    };
    let length = u32::try_from(program.len()).expect("a short program");
    assert!(
        executed > length,
        "the loop's passes are counted: {executed}"
    );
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

/// The walk up from an element in the text, by its parents, meets every
/// element, one out of the control view too, and is ended by the text's own
/// element, known by its runtime id.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn the_walk_up_ends_at_the_texts_own_element() {
    let app = MockApp::start_page();
    let page = Page::of(app.window());
    for (from, expected) in [
        ("news", &["news", "first"][..]),
        ("pear", &["pear", "inner", "fruit", "list"]),
    ] {
        let mut b = Builder::new();
        let text = text(&mut b, &page.document);
        let own = b.property_or_default(text.element, UIA_RuntimeIdPropertyId.0);
        let start = b.import_element(&page.element(from));
        let at = b.new_null_element();
        b.set(at, start);
        let passed = b.new_array();
        let passed = b.add_to_results(passed);
        b.while_(
            |b| {
                let id = b.property_or_default(at, UIA_RuntimeIdPropertyId.0);
                let (same, _) = same_id(b, id.assume(), own.assume(), 16);
                b.not(same)
            },
            |b| {
                let id = b.property_or_default(at, UIA_AutomationIdPropertyId.0);
                b.array_append(passed, id);
                let parent = b.navigate(at, NavigationDirection::Parent);
                b.set(at, parent);
            },
        );
        assert_eq!(strings(&run(b).get(passed).expect("the walk")), expected);
    }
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
    assert!(matches!(ran.get(before), Ok(Value::String(name)) if super::is(&name, "the news")));
    assert_eq!(HRESULT(ran.get(after).expect("a status")), GONE);
    assert!(matches!(ran.get(end), Ok(Value::String(name)) if super::is(&name, "Probe page")));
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
