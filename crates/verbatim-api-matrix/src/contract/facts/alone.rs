//! A program that asks one thing of an element beside the calls that do: one
//! answer, in fewer requests.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::{BatchStep, Done, Op, StepOutcome};
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::walk::{Ancestors, NodeReads, StepMove, Steps, UpBy, WalkStop};
use verbatim_protocol::peer::{ReadSet, ReaderRef, UiaNode};
use verbatim_reader_rules::platform::{ReadsBy, Runs};
use verbatim_reader_rules::run::Run;
use verbatim_win32::calls;

use crate::common::{Api, Driver, MockApp, Outcome, Reader, batch, element, path, read, window};

/// `property` of what `steps` lead to from `app`'s window, read as `reads` says,
/// and how many calls into the application it took.
fn way(
    app: &MockApp,
    steps: &[StepMove],
    property: PropertyId,
    reads: ReadsBy,
) -> (Option<PropertyValue>, u32) {
    let mut reader = Reader::new();
    let mut found = reader.keep(vec![path(window(app), steps, &[])]);
    let spent = Arc::new(Mutex::new((0, 0)));
    let mut kept: Vec<StepOutcome> = Vec::new();
    // Once to warm up what a thread keeps, such as a program built.
    for _ in 0..2 {
        let step = read(&element(found.last().expect("the element")), &[property]);
        let seen = Arc::clone(&spent);
        let drive: Driver = Box::new(move |platform, mut segment| {
            platform.run_as(Runs::Outpost(reads));
            let (before, began) = (calls::peek(), Instant::now());
            let ran = segment.run_calls(platform, 0);
            let took = began.elapsed().as_micros();
            *seen.lock().expect("held by no other") = (calls::peek().uia - before.uia, took);
            platform.run_as(Runs::Outpost(ReadsBy::Calls));
            ran
        });
        let run = Run::new(
            request(1),
            None,
            batch(vec![step]),
            TRACE,
            verbatim_extension_rules::built_in_window_rules(),
            verbatim_reader_rules::run::AnswerPrograms::default(),
        );
        let Outcome::Ran(run) = reader.worker.run_uncounted(run, drive) else {
            panic!("the step did not run");
        };
        kept.extend(run.finish());
    }
    let Some(StepOutcome::Done(Done::Read(node))) = kept.last() else {
        panic!("{kept:?}");
    };
    let value = node.values.0[0].value.clone().expect("a value");
    let (calls, took) = *spent.lock().expect("held by no other");
    println!("RESULT {property:?} by {reads:?}: {calls} calls, {took} us");
    reader.release_all(&mut [&mut kept, &mut found]);
    (value, calls)
}

/// Whether a text's document is read-only, a cell's headers, and the name of the item selected in
/// a combo box with no value, or of none.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn one_program_reads_what_several_calls_do() {
    use StepMove::{FirstChild, LastChild, Next};
    // One at a time: a second application waits for the first to end.
    let read = |app: &MockApp, steps: &[StepMove], property, calls| {
        let by_calls = way(app, steps, property, ReadsBy::Calls);
        let programs = way(app, steps, property, ReadsBy::Programs);
        assert_eq!(programs.0, by_calls.0);
        assert_eq!((programs.1, by_calls.1), (2, calls), "{property:?}");
        println!("RESULT it is {:?}", programs.0);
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

/// What Core asks a cell's outpost of its table (`features::CellRead`).
const TABLE: [PropertyId; 3] = [
    PropertyId::ContainingGrid,
    PropertyId::RowHeaderText,
    PropertyId::ColumnHeaderText,
];

/// The calls into the application of `asked` about what `steps` lead to, run as
/// `reads` says, its median time of 20, and the values `ids` of the last node it read.
fn cost(
    app: &MockApp,
    steps: &[StepMove],
    reads: Runs,
    ids: &[PropertyId],
    asked: impl Fn(&ReaderRef<UiaNode>) -> Op,
) -> (u32, u128, Vec<Option<PropertyValue>>) {
    let mut reader = Reader::new();
    let mut found = reader.keep(vec![path(window(app), steps, &[])]);
    let spent = Arc::new(Mutex::new(Vec::new()));
    let mut kept = Vec::new();
    // Once to warm up what a thread keeps, such as a program built.
    for _ in 0..21 {
        let step = asked(&element(found.last().expect("the element")));
        let seen = Arc::clone(&spent);
        let drive: Driver = Box::new(move |platform, mut segment| {
            platform.run_as(reads);
            let (before, began) = (calls::peek(), Instant::now());
            let ran = segment.run_calls(platform, 0);
            let took = began.elapsed().as_micros();
            let spent = (calls::peek().uia - before.uia, took);
            seen.lock().expect("held by no other").push(spent);
            platform.run_as(Runs::Outpost(ReadsBy::Calls));
            ran
        });
        let run = Run::new(
            request(1),
            None,
            batch(vec![step]),
            TRACE,
            verbatim_extension_rules::built_in_window_rules(),
            verbatim_reader_rules::run::AnswerPrograms::default(),
        );
        let Outcome::Ran(run) = reader.worker.run_uncounted(run, drive) else {
            panic!("the step did not run");
        };
        kept.extend(run.finish());
    }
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
    let mut spent = spent.lock().expect("held by no other").split_off(1);
    spent.sort_by_key(|(_, took)| *took);
    let (calls, took) = spent[spent.len() / 2];
    (calls, took, values)
}

/// How many are selected beside a selected focus, alone and beside a cell's table in
/// one request: a call for the item and one for its container.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_selected_items_count_costs_its_focus() {
    use StepMove::{FirstChild, LastChild, Previous};
    let app = MockApp::start_chosen(Api::Uia);
    let set = [PropertyId::SelectedInContainer];
    let programs = Runs::Outpost(ReadsBy::Programs);
    for (steps, count) in [
        (vec![LastChild, Previous, LastChild], Some(1)),
        (vec![LastChild, FirstChild], Some(2)),
        (vec![LastChild], None),
    ] {
        let told = cost(&app, &steps, programs, &set, |node| read(node, &set));
        println!("RESULT {count:?} selected: {told:?}");
        let calls = if count.is_some() { 2 } else { 1 };
        assert_eq!(
            (told.0, told.2),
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
    let programs = Runs::Outpost(ReadsBy::Programs);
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
        let told = cost(&app, &steps, programs, &set, |node| read(node, &set));
        println!("RESULT {can_be:?} selectable: {told:?}");
        assert_eq!(
            (told.0, told.2),
            (calls, vec![can_be.map(PropertyValue::Flag)])
        );
    }
}

/// What a cell that is the focus says of its table, read by calls, as the
/// listener would, and by programs, as its outpost does: one answer, by one call
/// for the cell and one for all its headers, however many; the listener's take one
/// call for each header, and four for one with a text. A control that is no cell
/// takes the one call. An entered cell is read alike from the focus inside it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_cells_headers_cost_its_focus() {
    let app = MockApp::start_headers();
    let read = |node: &ReaderRef<UiaNode>| read(node, &TABLE);
    for (what, place, calls, programs, column) in [
        ("no cell", 0, 1, 1, None),
        ("one header each way", 1, 3, 2, Some("Name 0")),
        ("four", 7, 9, 2, Some("Name 8 Name 10 Name 12 Name 14")),
        (
            "four texts",
            6,
            33,
            2,
            Some("Text 9 Text 11 Text 13 Text 15"),
        ),
    ] {
        let mut steps = vec![StepMove::LastChild];
        steps.resize(place + 1, StepMove::Previous);
        steps.push(StepMove::FirstChild);
        let by_calls = cost(&app, &steps, Runs::Listener, &TABLE, read);
        let by_programs = cost(&app, &steps, Runs::Outpost(ReadsBy::Programs), &TABLE, read);
        println!("RESULT {what}: {by_calls:?} and {by_programs:?}");
        assert_eq!((by_calls.0, by_programs.0), (calls, programs), "{what}");
        assert_eq!(by_calls.2, by_programs.2, "{what}");
        let told = column.map(|column| PropertyValue::Text(column.to_owned()));
        assert_eq!(by_programs.2[2], told, "{what}");
        assert_eq!(by_programs.2[0].is_some(), column.is_some(), "{what}");
        if place == 7 {
            steps.push(StepMove::FirstChild);
            let entered = cost(
                &app,
                &steps,
                Runs::Outpost(ReadsBy::Programs),
                &TABLE,
                |node| {
                    let step = Ancestors::Raw {
                        start: node.into(),
                        up: UpBy::Container,
                        include_start: false,
                        stop: WalkStop {
                            most: Steps::new(1),
                            ..WalkStop::default()
                        },
                        reads: NodeReads::always(ReadSet::of(&TABLE)),
                    };
                    BatchStep { step, when: None }.into()
                },
            );
            println!("RESULT {what}, entered: {entered:?}");
            assert_eq!(entered.2, by_programs.2);
        }
    }
}
