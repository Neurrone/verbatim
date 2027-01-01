//! Tests of the fact's reads.

use crate::platform::{ReadsBy, Value};
use crate::scripted::{Script, Scripted, el, most, uia_gone};
use crate::values::tests::{
    WINDOW, element, element_reading, gone, ids, key, of_uia, readings, shown, text,
};
use crate::values::{ControlReads, Told, cache_for, uia};
use verbatim_model::MAX_RANGE_BYTES;
use verbatim_model::property::{HeaderText, PropertyId, PropertyValue};
use verbatim_protocol::peer::{AppFailure, NodeRef, ReadSet};
use verbatim_windows_calls::api::program::ProgramFailure;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::utf16::Utf16;

/// A header with no text pattern: its name, value, description and class.
fn parts(name: &str, value: Option<&str>, description: &str, class: &str) -> HeaderText {
    HeaderText::Parts {
        name: Some(name.to_owned()),
        value: value.map(str::to_owned),
        description: Some(description.to_owned()),
        class_name: Some(class.to_owned()),
    }
}

/// One of no class that has a name alone.
fn named(name: &str) -> HeaderText {
    parts(name, None, "", "")
}

/// One with a text pattern.
fn whole(text: &str) -> HeaderText {
    HeaderText::Whole(text.to_owned())
}

/// What a property answers of `headers`.
fn told<const N: usize>(headers: [HeaderText; N]) -> PropertyValue {
    PropertyValue::HeaderTexts(headers.into())
}

/// What cells `e` and `f` say of their columns where a program answers `told` of
/// the headers they name, each asked once though both name "size" and `f` is one
/// of them, and what that took. The calls that follow are `then`'s.
fn two_cells(
    reads: ReadsBy,
    told: impl FnOnce(&mut Script),
    then: impl FnOnce(&mut Scripted),
) -> ([Result<Option<PropertyValue>, AppFailure>; 2], u32) {
    let mut script = element_reading(reads, &[]);
    let world = script.world();
    let headers = |names: &[&'static str]| Ok(Some(names.iter().copied().map(el).collect()));
    world
        .cached_elements(el("e"), uia::COLUMN_HEADER_ITEMS, headers(&["size", "f"]))
        .cached_elements(
            el("f"),
            uia::COLUMN_HEADER_ITEMS,
            headers(&["f", "text", "size"]),
        );
    world.runtime_id(el("e"), Ok(key("e")));
    told(world);
    then(&mut script);
    let set = ReadSet::<NodeRef>::of(&[PropertyId::ColumnHeaderText]);
    let mut lines = ControlReads::new(&set);
    let cells = [el("e"), el("f")];
    lines
        .read_headers(&mut script, WINDOW, cells.iter())
        .expect("no refusal");
    let read = cells.map(|cell| {
        let read = lines.read(&mut script, &cell, WINDOW, Told::none());
        read.expect("a read").0.remove(0).value
    });
    assert!(script.world().done(), "{script:?}");
    (read, script.take_counts().uia)
}

/// Element `header`, no other than the cell, caching `values` once refilled.
fn header(script: &mut Scripted, header: &'static str, values: &[(UiaPropertyId, Value)]) {
    let set = [
        PropertyId::Name,
        PropertyId::Value,
        PropertyId::Description,
        PropertyId::HasTextPattern,
    ];
    let cache = cache_for(&of_uia(&set));
    let world = script.world();
    world
        .runtime_id(el(header), Ok(key(header)))
        .refresh(el(header), &cache, Ok(el(header)));
    for property in &cache {
        world.caches(header, *property, &Value::Absent);
    }
    for (property, value) in values {
        world.caches(header, *property, value);
    }
}

/// A cell's headers but itself are answered one by one, in its order, one with no
/// text too: a text pattern's whole text, else the name, value, description and
/// class, blank or not, an item of File Explorer's without its value.
#[test]
fn a_cells_headers_are_answered_one_by_one_but_itself() {
    for (items, id) in [
        (uia::ROW_HEADER_ITEMS, PropertyId::RowHeaderText),
        (uia::COLUMN_HEADER_ITEMS, PropertyId::ColumnHeaderText),
    ] {
        let mut script = element(&[]);
        let names = ["e", "plain", "empty", "item", "text"].map(el).to_vec();
        script
            .world()
            .cached_elements(el("e"), items, Ok(Some(names)));
        script.world().runtime_id(el("e"), Ok(key("e")));
        header(
            &mut script,
            "plain",
            &[
                (uia::NAME, text("Size")),
                (uia::VALUE, text(" ")),
                (uia::HELP_TEXT, text("in bytes")),
            ],
        );
        header(&mut script, "empty", &[]);
        header(
            &mut script,
            "item",
            &[
                (uia::CLASS_NAME, text("UIItem")),
                (uia::NAME, text("readme")),
                (uia::VALUE, text("its value")),
            ],
        );
        header(
            &mut script,
            "text",
            &[
                (uia::NAME, text("unread")),
                (uia::HAS_TEXT, Value::Bool(true)),
            ],
        );
        script
            .world()
            .document(el("text"), Ok(Some(el("all"))))
            .text(
                el("all"),
                most(MAX_RANGE_BYTES + 1),
                Ok("on disk".encode_utf16().collect()),
            );
        assert_eq!(
            readings(&mut script, &[id]),
            [Ok(Some(told([
                parts("Size", Some(" "), "in bytes", ""),
                named(""),
                parts("readme", None, "", "UIItem"),
                whole("on disk"),
            ])))],
            "{id:?}"
        );
        assert!(script.world().done(), "{script:?}");
    }
}

/// The headers of a line's cells are read by one program, each once, from what it
/// cached of them and the text it read, with no call.
#[test]
fn a_lines_headers_are_read_by_one_program() {
    let cache = super::header_cache();
    let read = two_cells(
        ReadsBy::Programs,
        |world| {
            ids(world);
            for name in ["size 2", "f 2", "text 2"] {
                for property in &cache {
                    world.caches(name, *property, &Value::Absent);
                }
            }
            world.caches("size 2", uia::NAME, &text("Size"));
            world.caches("f 2", uia::NAME, &text("Own"));
            world.caches("text 2", uia::HAS_TEXT, &Value::Bool(true));
            let told = vec![
                Some((el("size 2"), None)),
                Some((el("f 2"), None)),
                Some((el("text 2"), Some(Utf16::from("on disk")))),
            ];
            let headers = vec![el("size"), el("f"), el("text")];
            world.headers(headers, cache.clone(), &Ok(told));
        },
        |_| (),
    );
    let first = Ok(Some(told([named("Size"), named("Own")])));
    assert_eq!(
        read,
        (
            [first, Ok(Some(told([whole("on disk"), named("Size")])))],
            1
        )
    );
}

/// One that the program could not read, all of a program that fails, and all where
/// none runs, are read by calls.
#[test]
fn a_header_no_program_read_is_read_by_calls() {
    let cache = super::header_cache();
    let headers = || vec![el("size"), el("f"), el("text")];
    let calls = |script: &mut Scripted| {
        header(script, "size", &[(uia::NAME, text("Size"))]);
        header(script, "f", &[(uia::NAME, text("Own"))]);
        header(script, "text", &[(uia::NAME, text("on disk"))]);
    };
    let both = [
        Ok(Some(told([named("Size"), named("Own")]))),
        Ok(Some(told([named("on disk"), named("Size")]))),
    ];
    let by_calls = two_cells(ReadsBy::Calls, |_| (), calls);
    assert_eq!(by_calls, (both.clone(), 4));
    let failed = Err(ProgramFailure::Execute(-7));
    let told = |world: &mut Script| {
        world.headers(headers(), cache.clone(), &failed);
    };
    assert_eq!(two_cells(ReadsBy::Programs, told, calls), (both, 5));

    // One gone since the cells named it fails their texts alone.
    let told = |world: &mut Script| {
        ids(world);
        for property in &cache {
            world.caches("f 2", *property, &Value::Absent);
            world.caches("text 2", *property, &Value::Absent);
        }
        let told = vec![None, Some((el("f 2"), None)), Some((el("text 2"), None))];
        world.headers(headers(), cache.clone(), &Ok(told));
        world.refresh(el("size"), &cache, Err(uia_gone()));
    };
    let read = two_cells(ReadsBy::Programs, told, |_| ());
    assert_eq!(read, ([Err(gone()), Err(gone())], 3));
}

/// An element that is no cell has no headers and no grid; a cell with none names
/// none.
#[test]
fn what_is_no_cell_has_no_headers_and_no_grid() {
    let set = [
        PropertyId::RowHeaderText,
        PropertyId::ColumnHeaderText,
        PropertyId::ContainingGrid,
    ];
    let mut script = element(&[]);
    for property in [
        uia::ROW_HEADER_ITEMS,
        uia::COLUMN_HEADER_ITEMS,
        uia::CONTAINING_GRID,
    ] {
        script.world().cached_elements(el("e"), property, Ok(None));
    }
    assert_eq!(readings(&mut script, &set), [Ok(None), Ok(None), Ok(None)]);
    let mut script = element(&[]);
    let none = Ok(Some(Vec::new()));
    script
        .world()
        .cached_elements(el("e"), uia::ROW_HEADER_ITEMS, none)
        .runtime_id(el("e"), Ok(key("e")));
    assert_eq!(readings(&mut script, &set[..1]), [Ok(Some(told([])))]);
}

/// A header, a grid or a list of them that has gone fails its property, never
/// the cell's others: NVDA catches none of these failures, and the cell itself
/// is still there.
#[test]
fn a_header_or_a_grid_that_has_gone_fails_alone() {
    let set = [
        PropertyId::Name,
        PropertyId::RowHeaderText,
        PropertyId::ColumnHeaderText,
        PropertyId::ContainingGrid,
    ];
    let mut script = element(&[(uia::NAME, text("4 KB"))]);
    script
        .world()
        .cached_elements(el("e"), uia::ROW_HEADER_ITEMS, Ok(Some(vec![el("row")])))
        .runtime_id(el("e"), Ok(key("e")))
        .runtime_id(el("row"), Err(uia_gone()))
        .same(el("row"), el("e"), Err(uia_gone()))
        .cached_elements(el("e"), uia::COLUMN_HEADER_ITEMS, Err(uia_gone()))
        .cached_elements(el("e"), uia::CONTAINING_GRID, Ok(Some(vec![el("grid")])))
        .runtime_id(el("grid"), Err(uia_gone()));
    assert_eq!(
        readings(&mut script, &set),
        [
            Ok(Some(shown("4 KB"))),
            Err(gone()),
            Err(gone()),
            Err(gone())
        ]
    );
}
