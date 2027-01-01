//! What a focus's commit reads of what holds the focus: how many are selected
//! there, and the table that it, or an ancestor it enters, is a cell of.

use verbatim_model::property::{HeaderText, PropertyId, PropertyValue};
use verbatim_model::{CellPosition, HANDLING_DEADLINE, Role, State, StateSet};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{AppFailure, PropertyRead};

use crate::Peer;
use crate::features::{CellRead, SelectionRead};
use crate::machinery::reducer::CHECK;
use crate::tests::APP;
use crate::tests::inputs::{
    FOUND, TIMED_OUT, answered, answers, control_of, finds, focuses, has, identified, walk,
};
use crate::tests::rig::{Did, Rig};

/// A place in a grid.
fn cell() -> PropertyRead {
    has(
        PropertyId::Cell,
        PropertyValue::Cell(CellPosition { row: 2, column: 3 }),
    )
}

/// A first focus on control 1, with ancestors 2, 3 and 4, those of `cells` being
/// cells, found: what Core did once it was.
fn focused(rig: &mut Rig, cells: &[u64]) -> Did {
    focused_on(rig, cells, &[])
}

/// The same, the focus having `own` values too.
fn focused_on(rig: &mut Rig, cells: &[u64], own: &[PropertyRead]) -> Did {
    let read = |number| {
        let given = cells.contains(&number).then(cell);
        let own = own.iter().filter(|_| number == 1).cloned();
        identified(number, 1, control_of(number, own.chain(given)))
    };
    assert_eq!(focuses(rig, 1, 1), ["ask Listener Read Ancestors"]);
    let above = walk(
        vec![read(2), read(3), read(4)],
        ReaderCrossingWalkEnd::Exhausted,
    );
    let steps = [Done::Read(read(1)), above].map(StepOutcome::Done);
    assert_eq!(rig.answer(Peer::Listener, answered(steps)), ["ask 40 Read"]);
    finds(rig, 1, 1)
}

/// What Core does of a focus once it is found, which `asked` ends before it is
/// said.
fn asks(asked: &str) -> Vec<&str> {
    [&FOUND[2..5], &[asked]].concat()
}

/// What a cell answers, and one that is none.
fn told() -> StepOutcome {
    let column = PropertyValue::HeaderTexts(vec![HeaderText::Whole("Size".to_owned())]);
    let values = answers::<CellRead>([has(PropertyId::ColumnHeaderText, column)]);
    StepOutcome::Done(Done::Read(identified(1, 1, values)))
}

/// A focused cell's table and headers are read before it is said, by one request
/// of its outpost, and are not said yet.
#[test]
fn a_focused_cells_headers_are_read_before_it_is_said() {
    let mut rig = Rig::listening_with(&[APP]);
    let did = focused(&mut rig, &[1]);
    assert_eq!(did, asks("ask 40 Read"));
    let asked = rig.read.take().expect("a read");
    for property in ["ContainingGrid", "RowHeaderText", "ColumnHeaderText"] {
        assert!(asked.contains(property), "{property} in {asked}");
    }
    assert_eq!(rig.answer(APP, answered([told()])), FOUND[5..]);
}

/// Those of an entered ancestor are read by a walk up from the focus that ends at
/// the outermost that is a cell, in the same request as the focus's own.
#[test]
fn an_entered_cells_headers_are_read_from_the_focus() {
    for (cells, asked, most) in [
        (&[3][..], "ask 40 Ancestors", 2),
        (&[1, 2], "ask 40 Read Ancestors", 1),
        (&[2, 4], "ask 40 Ancestors", 3),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        let did = focused(&mut rig, cells);
        assert_eq!(did, asks(asked), "{cells:?}");
        let ends = format!("Container None Some(Steps({most}))");
        assert_eq!(rig.ends_at, Some(ends), "{cells:?}");
        let read = |number| identified(number, 1, answers::<CellRead>([]));
        let nodes = (2..2 + most).map(read).collect();
        let above = StepOutcome::Done(walk(nodes, ReaderCrossingWalkEnd::Most));
        let own = cells.contains(&1).then(told);
        let did = rig.answer(APP, answered(own.into_iter().chain([above])));
        assert_eq!(did, FOUND[5..], "{cells:?}");
        assert_eq!(rig.decided(), [""; 0], "{cells:?}");
    }
}

/// A cell whose headers cannot be read is said without them.
#[test]
fn a_cell_whose_headers_cannot_be_read_is_said() {
    let mut rig = Rig::listening_with(&[APP]);
    let did = focused(&mut rig, &[1]);
    assert_eq!(did, asks("ask 40 Read"));
    let failed = answered([StepOutcome::Failed(TIMED_OUT)]);
    assert_eq!(rig.answer(APP, failed), FOUND[5..]);
    assert_eq!(
        rig.decided(),
        ["no cell table Step(Failed(Call(TimedOut)))"]
    );
}

/// Nor does a program that stops answering them keep it from being said.
#[test]
fn a_cell_whose_program_stops_answering_is_said() {
    let mut rig = Rig::listening_with(&[APP]);
    let did = focused(&mut rig, &[1]);
    assert_eq!(did, asks("ask 40 Read"));
    let did = rig.pass(HANDLING_DEADLINE + CHECK);
    assert_eq!(did, ["say c1", "cancel 40 Withdrawn"]);
    let why = "no cell table Unanswered(NotResponding)";
    assert_eq!(rig.decided(), [why]);
}

/// The role `role` and the states of an item that can be selected and take the
/// focus, and is selected when `selected`.
fn item(role: Role, selected: bool) -> Vec<PropertyRead> {
    let states = StateSet::new()
        .with(State::Selectable)
        .with(State::Focusable);
    let states = if selected {
        states.with(State::Selected)
    } else {
        states
    };
    vec![
        has(PropertyId::Role, PropertyValue::Role(role)),
        has(PropertyId::States, PropertyValue::States(states)),
    ]
}

/// The answer of `count` items selected in an item's container, or none.
fn selected(count: Option<u32>) -> StepOutcome {
    let count =
        count.map(|count| has(PropertyId::SelectedInContainer, PropertyValue::Count(count)));
    let values = answers::<SelectionRead>(count);
    StepOutcome::Done(Done::Read(identified(1, 1, values)))
}

/// The one selected item of its container says no "selected" on its focus; one of
/// several does, and so does one whose container is not told, as in NVDA
/// (`speech/speech.py` 797 to 816, `NVDAObjects/UIA/__init__.py` 1718 to 1745). One whose
/// count fails does too (`docs/parity/focus-announcement.md`, "A count of selected items
/// that fails").
#[test]
fn a_focus_that_is_the_only_one_selected_says_no_selected() {
    let mut failed = answers::<SelectionRead>([]);
    for answer in &mut failed.0 {
        if answer.id == PropertyId::SelectedInContainer {
            answer.value = Err(AppFailure::TimedOut);
        }
    }
    let failed = StepOutcome::Done(Done::Read(identified(1, 1, failed)));
    for (answer, said) in [
        (selected(Some(1)), "say c1 Tab"),
        (selected(Some(2)), "say c1 Tab Selected"),
        (selected(None), "say c1 Tab Selected"),
        (failed, "say c1 Tab Selected"),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        let did = focused_on(&mut rig, &[], &item(Role::Tab, true));
        assert_eq!(did, asks("ask 40 Read"));
        let asked = rig.read.take().expect("a read");
        assert!(asked.contains("SelectedInContainer"), "{asked}");
        assert_eq!(rig.answer(APP, answered([answer])), [said]);
        assert_eq!(rig.decided(), [""; 0]);
    }
}

/// A request that fails, or is never answered, leaves the focus said, "selected"
/// too.
#[test]
fn a_selected_focus_whose_container_is_not_read_is_said() {
    let mut rig = Rig::listening_with(&[APP]);
    focused_on(&mut rig, &[], &item(Role::Tab, true)).said();
    let failed = answered([StepOutcome::Failed(TIMED_OUT)]);
    assert_eq!(rig.answer(APP, failed), ["say c1 Tab Selected"]);
    let why = "no selected count Step(Failed(Call(TimedOut)))";
    assert_eq!(rig.decided(), [why]);
    let mut rig = Rig::listening_with(&[APP]);
    focused_on(&mut rig, &[], &item(Role::Tab, true)).said();
    let did = rig.pass(HANDLING_DEADLINE + CHECK);
    assert_eq!(did, ["say c1 Tab Selected", "cancel 40 Withdrawn"]);
    let why = "no selected count Unanswered(NotResponding)";
    assert_eq!(rig.decided(), [why]);
}

/// A selected cell's count is a step of the one request its table is read by, and
/// is used though the table's step failed.
#[test]
fn a_selected_cells_count_is_read_with_its_table() {
    let mut rig = Rig::listening_with(&[APP]);
    let did = focused_on(&mut rig, &[1], &item(Role::Cell, true));
    assert_eq!(did, asks("ask 40 Read Read"));
    let steps = [StepOutcome::Failed(TIMED_OUT), selected(Some(1))];
    assert_eq!(rig.answer(APP, answered(steps)), ["say c1"]);
    let why = "no cell table Step(Failed(Call(TimedOut)))";
    assert_eq!(rig.decided(), [why]);
}

/// Nothing is asked where the count decides no word: of an item whose role never
/// says "selected" on a focus, and of one that is not selected.
#[test]
fn a_focus_whose_selected_is_decided_without_it_is_asked_no_count() {
    for (role, is_selected, said) in [
        (Role::ListItem, true, "say c1"),
        (Role::TreeItem, true, "say c1"),
        (Role::CheckBox, true, "say c1 CheckBox not Checked"),
        (Role::Tab, false, "say c1 Tab"),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        let did = focused_on(&mut rig, &[], &item(role, is_selected));
        assert_eq!(did, asks(said), "{role:?}");
    }
}
