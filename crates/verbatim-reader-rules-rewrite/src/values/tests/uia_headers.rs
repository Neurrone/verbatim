//! What a cell says of its table: the grid it is in and its headers' texts.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{MAX_RANGE_BYTES, objects::RuntimeId};
use verbatim_protocol::peer::{AppFailure, NodeRef, ReadSet};
use verbatim_windows_calls::api::program::{Beside, Header};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::utf16::Utf16;

use super::{cache_for, element, of_uia, readings, shown, text, uia};
use crate::platform::{CallError, GoneBy, Value};
use crate::scripted::{Scripted, el, most, uia_gone};
use crate::values::{ControlReads, Told};

/// How a call on what has gone fails its property.
fn gone() -> AppFailure {
    let CallError::Gone(GoneBy::Answer(code)) = uia_gone() else {
        panic!("an element gone is told by its code");
    };
    AppFailure::Code(code)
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
        .same(el(header), el("e"), Ok(false))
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
        script.world().same(el("e"), el("e"), Ok(true));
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

/// The headers that a program told are read from what it cached of them and the
/// text it read, with no call.
#[test]
fn the_headers_a_program_told_are_read_with_no_call() {
    let mut script = element(&[]);
    let world = script.world();
    for property in super::super::table_facts::header_cache() {
        world.caches("plain", property, &Value::Absent);
        world.caches("text", property, &Value::Absent);
    }
    world.caches("plain", uia::NAME, &text("Size"));
    world.caches("text", uia::HAS_TEXT, &Value::Bool(true));
    let header = |name, text: Option<&str>| Header {
        element: el(name),
        text: text.map(Utf16::from),
    };
    let beside = Beside {
        columns: Some(vec![header("plain", None), header("text", Some("on disk"))]),
        ..Beside::NONE
    };
    let told = Told {
        read_only: None,
        beside,
    };
    let set = ReadSet::<NodeRef>::of(&[PropertyId::ColumnHeaderText]);
    let read = ControlReads::new(&set).read(&mut script, &el("e"), super::WINDOW, told);
    let value = read.expect("a read").0.remove(0).value;
    assert_eq!(value, Ok(Some(shown("Size on disk"))));
    assert_eq!(script.take_counts().uia, 0);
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
        .cached_elements(el("e"), uia::ROW_HEADER_ITEMS, none);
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
