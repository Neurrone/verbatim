//! A program that asks one thing of an element beside the calls that do: one
//! answer, in fewer requests.

use std::marker::PhantomData;

use verbatim_core::features::CellRead;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::{Done, Op, StepOutcome};
use verbatim_protocol::peer::step::{Ancestors, Step as _};
use verbatim_protocol::peer::walk::{StepMove, Steps, UpBy, WalkStop};
use verbatim_protocol::peer::{PropertySet as _, ReaderRef, UiaNode};
use verbatim_reader_rules::platform::{ReadsBy, Runs};

use super::super::step_read_text_with_formatting::headers;
use crate::common::{Api, Driver, MockApp, Reader, element, path, read, window};

/// The calls into the application of `asked` about what `steps` lead to from `app`'s
/// window, run as `reads` says, and the values `ids` of the last node it read.
fn told(
    app: &MockApp,
    steps: &[StepMove],
    reads: Runs,
    ids: &[PropertyId],
    asked: impl Fn(&ReaderRef<UiaNode>) -> Op,
) -> (u32, Vec<Option<PropertyValue>>) {
    let mut reader = Reader::new();
    let mut found = reader.keep(vec![path(window(app), steps, &[])]);
    let way = || -> Driver {
        Box::new(move |platform, mut segment| {
            platform.run_as(reads);
            let ran = segment.run_calls(platform, 0);
            platform.run_as(Runs::Outpost(ReadsBy::Calls));
            ran
        })
    };
    // Once to warm up what a thread keeps, such as a program built.
    let [warm, last] = [(); 2].map(|()| {
        let step = asked(&element(found.last().expect("the element")));
        reader.measured(step, way())
    });
    println!(
        "RESULT {ids:?}, {reads:?}: {} calls, {:?}",
        last.calls, last.took
    );
    let calls = last.calls;
    let mut kept = vec![warm.outcome, last.outcome];
    let node = match kept.last() {
        Some(StepOutcome::Done(Done::Read(node))) => node,
        Some(StepOutcome::Done(Done::Ancestors(walked))) => {
            walked.nodes.last().expect("an ancestor")
        }
        other => panic!("{other:?}"),
    };
    let value = |id: &PropertyId| node.values.answer(*id).expect("asked").value.clone();
    let values = ids.iter().map(|id| value(id).expect("a value")).collect();
    reader.release_all(&mut [&mut kept, &mut found]);
    (calls, values)
}

/// [`told`] of a step that reads `ids` and no more.
fn read_as(
    app: &MockApp,
    steps: &[StepMove],
    reads: Runs,
    ids: &[PropertyId],
) -> (u32, Vec<Option<PropertyValue>>) {
    told(app, steps, reads, ids, |node| read(node, ids))
}

/// How an outpost reads where programs run.
const PROGRAMS: Runs = Runs::Outpost(ReadsBy::Programs);

/// Whether a text's document is read-only, a cell's headers, and the name of the item selected in
/// a combo box with no value, or of none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn one_program_reads_what_several_calls_do() {
    use StepMove::{FirstChild, LastChild, Next};
    // One at a time: a second application waits for the first to end.
    let read = |app: &MockApp, steps: &[StepMove], property, calls| {
        let by_calls = read_as(app, steps, Runs::Outpost(ReadsBy::Calls), &[property]);
        let programs = read_as(app, steps, PROGRAMS, &[property]);
        assert_eq!(programs.1, by_calls.1);
        assert_eq!((programs.0, by_calls.0), (2, calls), "{property:?}");
        println!("RESULT it is {:?}", programs.1);
    };
    let app = MockApp::start_lacking();
    read(&app, &[LastChild, LastChild], PropertyId::States, 4);
    drop(app);
    let app = MockApp::start_cells();
    read(&app, &[LastChild, FirstChild, Next], PropertyId::Value, 3);
    let first = [LastChild, FirstChild];
    read(&app, &first, PropertyId::ColumnHeaderText, 7);
    read(
        &app,
        &[LastChild, FirstChild, Next, Next],
        PropertyId::Value,
        2,
    );
}

/// How many are selected beside a selected focus, alone and beside a cell's table in
/// one request: a call for the item and one for its container.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_selected_items_count_costs_its_focus() {
    use StepMove::{FirstChild, LastChild, Previous};
    let app = MockApp::start_chosen(Api::Uia);
    let set = [PropertyId::SelectedInContainer];
    for (steps, count) in [
        (vec![LastChild, Previous, LastChild], Some(1)),
        (vec![LastChild, FirstChild], Some(2)),
        (vec![LastChild], None),
    ] {
        let calls = if count.is_some() { 2 } else { 1 };
        assert_eq!(
            read_as(&app, &steps, PROGRAMS, &set),
            (calls, vec![count.map(PropertyValue::Count)])
        );
    }
}

/// Whether its text can be selected, asked beside a focus's name: a call for
/// the item, and for a text whose role does not say, one for its pattern and one
/// on it; an edit field and a text with no pattern take the item's alone.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn whether_its_text_can_be_selected_costs_a_focus_of_another_role() {
    use StepMove::{LastChild, Previous};
    let app = MockApp::start_text_selection();
    let set = [PropertyId::TextCanBeSelected];
    for (steps, calls, can_be) in [
        (vec![LastChild], 1, None),
        (vec![LastChild, Previous], 1, None),
        (
            vec![LastChild, Previous, Previous, Previous],
            3,
            Some(false),
        ),
        (
            vec![LastChild, Previous, Previous, Previous, Previous],
            3,
            Some(true),
        ),
    ] {
        assert_eq!(
            read_as(&app, &steps, PROGRAMS, &set),
            (calls, vec![can_be.map(PropertyValue::Flag)])
        );
    }
}

/// What Core asks a cell of its table ([`CellRead`]), read by calls, as the
/// listener would, and by programs, as its outpost does: one answer, by one call
/// for the cell and one for all its headers, however many; the listener's take one
/// call for each header, and four for one with a text. A control that is no cell
/// takes the one call. An entered cell is read alike from the focus inside it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_cells_headers_cost_its_focus() {
    let app = MockApp::start_headers();
    let set = CellRead::PROPERTIES;
    for (what, place, calls, programs, column) in [
        ("no cell", 0, 1, 1, None),
        ("one header each way", 1, 3, 2, Some(&["Name 0"][..])),
        (
            "four",
            7,
            9,
            2,
            Some(&["Name 8", "Name 10", "Name 12", "Name 14"]),
        ),
        (
            "four texts",
            6,
            33,
            2,
            Some(&["Text 9", "Text 11", "Text 13", "Text 15"]),
        ),
    ] {
        let mut steps = vec![StepMove::LastChild];
        steps.resize(place + 1, StepMove::Previous);
        steps.push(StepMove::FirstChild);
        let by_calls = read_as(&app, &steps, Runs::Listener, set);
        let by_programs = read_as(&app, &steps, PROGRAMS, set);
        println!("RESULT {what}: {by_programs:?}");
        assert_eq!((by_calls.0, by_programs.0), (calls, programs), "{what}");
        assert_eq!(by_calls.1, by_programs.1, "{what}");
        let value = |id| {
            let place = set.iter().position(|asked| *asked == id);
            by_programs.1[place.expect("Core asks it")].as_ref()
        };
        let names = column.map(|names| names.iter().map(ToString::to_string).collect());
        let read = value(PropertyId::ColumnHeaderText).map(headers);
        assert_eq!(read, names, "{what}");
        let grid = value(PropertyId::ContainingGrid);
        assert_eq!(grid.is_some(), column.is_some(), "{what}");
        if place == 7 {
            steps.push(StepMove::FirstChild);
            let entered = told(&app, &steps, PROGRAMS, set, |node| {
                let step = Ancestors::<CellRead> {
                    start: node.into(),
                    up: UpBy::Container,
                    include_start: false,
                    stop: WalkStop {
                        before: Vec::new(),
                        at: None,
                        most: Steps::new(1),
                    },
                    set: PhantomData,
                };
                step.op(None)
            });
            assert_eq!(entered.1, by_programs.1);
        }
    }
}
