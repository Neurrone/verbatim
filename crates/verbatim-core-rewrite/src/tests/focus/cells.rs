//! What a focus's commit reads of the table that the focus, or an ancestor it
//! enters, is a cell of.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{CellPosition, HANDLING_DEADLINE};
use verbatim_protocol::peer::PropertyRead;
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use crate::Peer;
use crate::features::CellRead;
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
    let read = |number| {
        let given = cells.contains(&number).then(cell);
        identified(number, 1, control_of(number, given))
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
    let column = PropertyValue::Text("Size".to_owned());
    let values = answers::<CellRead>([has(PropertyId::ColumnHeaderText, column)]);
    StepOutcome::Done(Done::Read(identified(1, 1, values)))
}

/// A focus that is no cell, and enters none, asks nothing more than it did.
#[test]
fn a_focus_that_is_no_cell_is_asked_for_no_headers() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focused(&mut rig, &[]), FOUND[2..]);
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
