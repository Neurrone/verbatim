//! A program that asks one thing of an element beside the calls that do: one
//! answer, in fewer requests.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::walk::StepMove;
use verbatim_reader_rules_rewrite::platform::{ReadsBy, Runs};
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_win32::calls;

use crate::common::{Driver, MockApp, Outcome, Reader, batch, element, path, read, window};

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
        let run = Run::new(request(1), None, batch(vec![step]), TRACE);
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
