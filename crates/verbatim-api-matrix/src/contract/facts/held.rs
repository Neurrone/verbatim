//! An application that stops answering in the middle of a program.

use std::sync::mpsc;
use std::time::Instant;

use verbatim_protocol::peer::Failure;
use verbatim_protocol::peer::batch::StepOutcome;
use verbatim_reading::programs::{self, Next, Stopped, Unread};
use verbatim_windows_calls::api::program::ProgramFailure;
use verbatim_windows_calls::failure::AppFailure;

use crate::common::{
    Api, Child, Driver, MockApp, Outcome, Reader, SHORT, batch, caret, ended_at, lines, reached,
    run_of, shorten_the_transaction_timeout,
};

/// A caret and a read of its text, in one program as the product sends them, whose first
/// call mockapp holds and never answers: the program ends as timed out once the
/// process's transaction timeout has passed, and the calls that then make its steps
/// again fail so too with no wait of their own, by the client's connection recovery
/// (`books/dev/src/explanation/windows/uia.md`).
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_held_program_ends_at_the_transaction_timeout() {
    shorten_the_transaction_timeout();
    let mut app = MockApp::start(Api::Uia);
    let mut reader = Reader::new();
    let (notes, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let (tell, told) = mpsc::channel();
    let drive: Driver = Box::new(move |platform, mut segment| {
        while let Some(next) = programs::next(platform, &mut segment) {
            let Next::Program(ran) = next else {
                panic!("not a program: {next:?}");
            };
            tell.send((ran.first, ran.last, ran.stopped, Instant::now()))
                .expect("the test waits");
            programs::answer(platform, &mut segment, *ran)?;
        }
        Ok(())
    });
    let run = run_of(2, batch(vec![caret(notes.clone()), lines(notes)]));
    app.hold();
    let began = Instant::now();
    let outcome = reader.worker.run_uncounted(run, drive);
    let took = began.elapsed();
    let held = app.held();
    app.release();
    let programs: Vec<_> = told.iter().collect();
    let [(first, last, stopped, ended)] = programs.as_slice() else {
        panic!("not one program: {programs:?}");
    };
    println!(
        "RESULT held {held}; the program ended after {:?}, all after {took:?}",
        *ended - began
    );
    assert_eq!((*first, *last), (0, 1), "both steps are in the program");
    let Some(Stopped::Failed(Unread::Failed(ProgramFailure::Failed { extended_error, .. }))) =
        stopped
    else {
        panic!("{stopped:?}");
    };
    assert_eq!(*extended_error, AppFailure::TimedOut.code());
    ended_at(SHORT, *ended - began);
    ended_at(SHORT, took);
    let Outcome::Ran(run) = outcome else {
        panic!("{outcome:?}");
    };
    let steps = run.finish();
    let timed_out = |step: &StepOutcome| {
        matches!(
            step,
            StepOutcome::Failed(Failure::Call(AppFailure::TimedOut))
        )
    };
    assert!(steps.len() == 2 && steps.iter().all(timed_out), "{steps:?}");
    reader.release_all(&mut [&mut kept]);
}
