//! How a program's answer carries a property whose value is itself an element
//! or a list of them: the grid a cell is in and the headers it has, which a
//! text's controls are read with, and what one of them that has gone does.

use verbatim_uia::Uia;
use verbatim_uia_rops::{Builder, Error, Operation, Reg, Status, Value, kind};
use windows::Win32::System::Variant::{VT_ARRAY, VT_UNKNOWN};
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, TextUnit_Character, UIA_GridItemContainingGridPropertyId,
    UIA_NamePropertyId, UIA_PROPERTY_ID, UIA_TableItemColumnHeaderItemsPropertyId,
    UIA_TableItemRowHeaderItemsPropertyId,
};
use windows::core::HRESULT;

use super::{GONE, Page, find, go, link, range, run, span, text};
use crate::common::{Api, MockApp};

/// How a run that answers nothing ends.
type Failed = (Status, HRESULT);

/// The properties, each with the kind of value a cached one is.
const ASKED: [UIA_PROPERTY_ID; 3] = [
    UIA_GridItemContainingGridPropertyId,
    UIA_TableItemRowHeaderItemsPropertyId,
    UIA_TableItemColumnHeaderItemsPropertyId,
];

/// A program that answers the cell with its name and `asked` cached, reads its
/// text, which a `disconnect <id> RangeGetText` waits for, and reads the cell
/// again.
fn program(cell: &IUIAutomationElement, asked: UIA_PROPERTY_ID) -> (Operation, Reg<kind::Array>) {
    let mut b = Builder::new();
    let cell = b.import_element(cell);
    let request = b.new_cache_request();
    b.cache_request_add_property(request, UIA_NamePropertyId.0);
    b.cache_request_add_property(request, asked.0);
    b.populate_cache(cell, request);
    let found = b.new_array();
    let found = b.add_to_results(found);
    b.array_append(found, cell);
    let pattern = b.get_text_pattern(cell, false);
    let whole = b.text_pattern_get_document_range(pattern);
    let unit = b.int(TextUnit_Character.0);
    b.text_range_expand_to_enclosing_unit(whole, unit);
    let all = b.int(-1);
    let _ = b.text_range_get_text(whole, all);
    b.try_catch(
        |b| {
            let _ = b.property_or_default(cell, UIA_NamePropertyId.0);
        },
        |b, _| {
            let first = b.uint(0);
            let none = b.new_null();
            b.array_set_at(found, first, none);
        },
    );
    (b.finish(), found)
}

/// Whether a cached property is an element, or a list of them, or the code its
/// read fails with.
#[expect(
    unsafe_code,
    clippy::multiple_unsafe_ops_per_block,
    reason = "a raw COM call on a live element, and the type of the value it answers"
)]
fn holds_elements(cell: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> Result<bool, HRESULT> {
    // SAFETY: a live interface; the variant's type is read alone.
    unsafe {
        let value = cell
            .GetCachedPropertyValue(property)
            .map_err(|error| error.code())?;
        let kind = value.Anonymous.Anonymous.vt;
        Ok(kind == VT_UNKNOWN || kind.0 == VT_ARRAY.0 | VT_UNKNOWN.0)
    }
}

/// What `asked` is of the cell a program answers, `gone` told to mockapp first:
/// whether it holds elements, or the code its read fails with; or how the run
/// ends, when it answers nothing.
fn answered(gone: Option<&str>, asked: UIA_PROPERTY_ID) -> Result<Result<bool, HRESULT>, Failed> {
    let mut app = MockApp::start_details(Api::Uia);
    let client = Uia::new().expect("a client");
    let window = client
        .window_live(isize::from(app.window()))
        .expect("mockapp's window");
    let cell = find(&client, &window, (UIA_NamePropertyId, "Disks"));
    if let Some(command) = gone {
        app.apply(command);
    }
    let (operation, found) = program(&cell, asked);
    let ran = match operation.execute() {
        Ok(ran) => ran,
        Err(Error::Failed(failure)) => {
            assert_eq!(failure.opcode, None, "no instruction failed");
            return Err((failure.status, failure.extended_error));
        }
        Err(other) => panic!("{gone:?} {asked:?}: {other:?}"),
    };
    let found = ran.get(found).expect("the answer");
    let [Value::Element(cell)] = found.as_slice() else {
        panic!("{gone:?} {asked:?}: {found:?}");
    };
    Ok(holds_elements(cell.with_defaults(), asked))
}

/// A cell answered by a program keeps the grid and the headers its cache was
/// filled with, as after a call. One that had gone before the run takes at most
/// its own property away: the grid's read fails, and the headers are listed
/// still, each to fail when it is read. One that goes in the middle of the run,
/// after the cache was filled, fails the run at its end, though the cell itself
/// is there and was read again; the readers' calls then answer the steps.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_cells_grid_and_headers_are_kept_in_a_runs_answer() {
    let [grid, rows, columns] = ASKED;
    for asked in ASKED {
        assert_eq!(answered(None, asked), Ok(Ok(true)), "{asked:?}");
        let gone = answered(Some("disconnect notes RangeGetText"), asked);
        assert_eq!(gone, Err((Status::ExecutionFailure, GONE)), "{asked:?}");
    }
    let gone = Some("disconnect notes");
    assert_eq!(answered(gone, grid), Ok(Err(GONE)));
    assert_eq!(answered(gone, rows), Ok(Ok(true)));
    assert_eq!(answered(gone, columns), Ok(Ok(true)));
}

/// A child that goes in the middle of a run, once it is listed: the fill of its
/// cache fails no instruction, so does not show that it has gone, and another
/// read of its range's children fails, which is caught; the run answers, and
/// the process that asked goes on. The plain call that
/// reads a range's children with a cache ends the caller's process there, so
/// neither the readers nor a program makes it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_child_gone_in_a_run_fails_what_reads_it_alone() {
    let mut app = MockApp::start_page();
    let page = Page::of(app.window());
    app.apply("disconnect news RangeGetText");
    let mut b = Builder::new();
    let text = text(&mut b, &page.document);
    let link = link(&mut b, &text);
    go(&mut b, &text);
    let codes = b.new_array();
    let codes = b.add_to_results(codes);
    b.try_catch(
        |b| {
            let request = b.new_cache_request();
            b.cache_request_add_property(request, UIA_NamePropertyId.0);
            b.populate_cache(link, request);
            let zero = b.int(0);
            b.array_append(codes, zero);
        },
        |b, status| b.array_append(codes, status),
    );
    b.try_catch(
        |b| {
            let part = range(b, &text, span("the news and"));
            let _ = b.text_range_get_children(part);
            let zero = b.int(0);
            b.array_append(codes, zero);
        },
        |b, status| b.array_append(codes, status),
    );
    let codes = run(b).get(codes).expect("the codes");
    assert!(
        matches!(codes.as_slice(), [Value::Int(0), Value::Int(children)]
            if HRESULT(*children) == GONE),
        "{codes:?}"
    );
}
