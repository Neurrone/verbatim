//! What a cell says of its table: the grid it is in and its headers' texts.

use verbatim_model::MAX_RANGE_BYTES;
use verbatim_model::objects::{ElementKey, RuntimeId};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::{AppFailure, NodeRef, ReadSet};
use verbatim_windows_calls::api::program::ProgramFailure;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::utf16::Utf16;

use super::{cache_for, element, element_reading, of_uia, readings, shown, text, uia};
use crate::platform::{CallError, GoneBy, ReadsBy, Value};
use crate::scripted::{Script, Scripted, el, most, uia_gone};
use crate::values::{ControlReads, Told};

/// How a call on what has gone fails its property.
fn gone() -> AppFailure {
    let CallError::Gone(GoneBy::Answer(code)) = uia_gone() else {
        panic!("an element gone is told by its code");
    };
    AppFailure::Code(code)
}

/// The runtime id of the element named `name`.
fn key(name: &str) -> ElementKey {
    let id: Vec<i32> = name.bytes().map(i32::from).collect();
    verbatim_protocol::peer::fixtures::element_key(&id)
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

/// A cell's headers are their texts but its own, those of none left out: a
/// text pattern's whole text, else the name, value and description that are not
/// blank, and an item of File Explorer's without its value.
#[test]
fn a_cells_headers_are_their_texts_but_its_own() {
    for (items, id) in [
        (uia::ROW_HEADER_ITEMS, PropertyId::RowHeaderText),
        (uia::COLUMN_HEADER_ITEMS, PropertyId::ColumnHeaderText),
    ] {
        let mut script = element(&[]);
        let named = ["e", "plain", "empty", "item", "text"].map(el).to_vec();
        script
            .world()
            .cached_elements(el("e"), items, Ok(Some(named)));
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
            [Ok(Some(shown("Size in bytes readme on disk")))],
            "{id:?}"
        );
        assert!(script.world().done(), "{script:?}");
    }
}

/// The runtime ids of the headers that the two cells name.
fn ids(world: &mut Script) {
    for name in ["f", "size", "text"] {
        world.runtime_id(el(name), Ok(key(name)));
    }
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
    let named = |names: &[&'static str]| Ok(Some(names.iter().copied().map(el).collect()));
    world
        .cached_elements(el("e"), uia::COLUMN_HEADER_ITEMS, named(&["size", "f"]))
        .cached_elements(
            el("f"),
            uia::COLUMN_HEADER_ITEMS,
            named(&["f", "text", "size"]),
        );
    world.runtime_id(el("e"), Ok(key("e")));
    told(world);
    then(&mut script);
    let set = ReadSet::<NodeRef>::of(&[PropertyId::ColumnHeaderText]);
    let mut lines = ControlReads::new(&set);
    let cells = [el("e"), el("f")];
    lines
        .read_headers(&mut script, super::WINDOW, cells.iter())
        .expect("no refusal");
    let read = cells.map(|cell| {
        let read = lines.read(&mut script, &cell, super::WINDOW, Told::none());
        read.expect("a read").0.remove(0).value
    });
    assert!(script.world().done(), "{script:?}");
    (read, script.take_counts().uia)
}

/// The headers of a line's cells are read by one program, each once, from what it
/// cached of them and the text it read, with no call.
#[test]
fn a_lines_headers_are_read_by_one_program() {
    let cache = super::super::table_facts::header_cache();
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
    let said = |said| Ok(Some(shown(said)));
    assert_eq!(read, ([said("Size Own"), said("on disk Size")], 1));
}

/// One that the program could not read, all of a program that fails, and all where
/// none runs, are read by calls.
#[test]
fn a_header_no_program_read_is_read_by_calls() {
    let cache = super::super::table_facts::header_cache();
    let headers = || vec![el("size"), el("f"), el("text")];
    let calls = |script: &mut Scripted| {
        header(script, "size", &[(uia::NAME, text("Size"))]);
        header(script, "f", &[(uia::NAME, text("Own"))]);
        header(script, "text", &[(uia::NAME, text("on disk"))]);
    };
    let said = |said| Ok(Some(shown(said)));
    let both = [said("Size Own"), said("on disk Size")];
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

/// An element that is no cell has no headers and no grid; a cell with none has
/// an empty text.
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
    assert_eq!(readings(&mut script, &set[..1]), [Ok(Some(shown("")))]);
}

/// A cell's grid is told by its runtime id.
#[test]
fn a_cells_grid_is_its_runtime_id() {
    let mut script = element(&[]);
    let key = verbatim_protocol::peer::fixtures::element_key(&[42, 4]);
    let id: RuntimeId = key.clone().into();
    script
        .world()
        .cached_elements(el("e"), uia::CONTAINING_GRID, Ok(Some(vec![el("grid")])))
        .runtime_id(el("grid"), Ok(key));
    assert_eq!(
        readings(&mut script, &[PropertyId::ContainingGrid]),
        [Ok(Some(PropertyValue::RuntimeId(id)))]
    );
}

/// How many are selected beside an item is its container's count, by one call on it:
/// none for one that names no container, or one that has no count; one that is gone
/// fails the property alone.
#[test]
fn how_many_are_selected_is_what_the_container_counts() {
    let read = |named: Option<Vec<_>>, count: Option<Value>| {
        let mut script = element(&[]);
        let world = script.world();
        if named.as_ref().is_some_and(|named| !named.is_empty()) {
            let filled = count.as_ref().map(|_| el("list")).ok_or_else(uia_gone);
            world.refresh(el("list"), &[uia::SELECTED_COUNT], filled);
        }
        if let Some(count) = count {
            world.caches("list", uia::SELECTED_COUNT, &count);
        }
        world.cached_elements(el("e"), uia::SELECTION_CONTAINER, Ok(named));
        readings(&mut script, &[PropertyId::SelectedInContainer])
    };
    let list = || Some(vec![el("list")]);
    for count in [1, 2] {
        let told = Ok(Some(PropertyValue::Count(count)));
        let count = Value::I4(i32::try_from(count).expect("a count"));
        assert_eq!(read(list(), Some(count)), [told]);
    }
    assert_eq!(read(list(), Some(Value::Absent)), [Ok(None)]);
    for none in [None, Some(Vec::new())] {
        assert_eq!(read(none, None), [Ok(None)]);
    }
    assert_eq!(read(list(), None), [Err(gone())]);
}

/// What an element controls is told by the runtime ids of the elements its cache
/// names, in order: none for one that names none, and one gone among them fails
/// the property alone.
#[test]
fn what_an_element_controls_is_its_runtime_ids() {
    let key = |last| verbatim_protocol::peer::fixtures::element_key(&[42, last]);
    let controls = |named: Option<Vec<_>>, second| {
        let mut script = element(&[(uia::NAME, text("Search"))]);
        let world = script.world();
        if named.as_ref().is_some_and(|named| !named.is_empty()) {
            world
                .runtime_id(el("list"), Ok(key(4)))
                .runtime_id(el("pane"), second);
        }
        world.cached_elements(el("e"), uia::CONTROLLER_FOR, Ok(named));
        readings(&mut script, &[PropertyId::Name, PropertyId::ControllerFor])
    };
    let name = Ok(Some(shown("Search")));
    let both = Some(vec![el("list"), el("pane")]);
    let ids = vec![key(4).into(), key(5).into()];
    assert_eq!(
        controls(both.clone(), Ok(key(5))),
        [name.clone(), Ok(Some(PropertyValue::RuntimeIds(ids)))]
    );
    assert_eq!(controls(both, Err(uia_gone())), [name.clone(), Err(gone())]);
    for none in [None, Some(Vec::new())] {
        assert_eq!(controls(none, Ok(key(5))), [name.clone(), Ok(None)]);
    }
}

/// An element that controls more than 16 is told to control the first 16, with
/// one log line, and no call is made for the rest.
#[test]
fn an_element_that_controls_very_many_is_told_with_the_first() {
    let key = |last| verbatim_protocol::peer::fixtures::element_key(&[42, last]);
    let named = |count: usize| {
        let mut script = element(&[]);
        let world = script.world();
        world.runtime_id(el("item"), Ok(key(4)));
        world.cached_elements(
            el("e"),
            uia::CONTROLLER_FOR,
            Ok(Some(vec![el("item"); count])),
        );
        let (read, lines) =
            verbatim_test_log::logged(|| readings(&mut script, &[PropertyId::ControllerFor]));
        let Some(Ok(Some(PropertyValue::RuntimeIds(ids)))) = read.into_iter().next() else {
            panic!("the ids are read");
        };
        (ids.len(), lines.len())
    };
    assert_eq!(named(16), (16, 0));
    assert_eq!(named(17), (16, 1));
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
