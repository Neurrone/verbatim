//! A remote program's reads parsed against the steps it ran: only reads that
//! start at the segment's next step, one for each step, each of its step's
//! kind, parse.

use std::cmp::Ordering;

use verbatim_model::batch::WindowOf;
use verbatim_model::peer::batch::{BatchStep, ComparePoints, Op, Point, Subject, Visible};
use verbatim_model::{Backend, WindowHandle};

use super::{Misread, ProgramReads, Raw, VisibleRead};

fn subject() -> Subject {
    Subject::Window {
        which: WindowOf::Handle(WindowHandle(1)),
        backend: Backend::Uia,
        visible: false,
    }
}

/// A `Visible` at 0 and a `ComparePoints` at 1.
fn steps() -> Vec<BatchStep> {
    let visible = Op::Visible(Box::new(Visible { subject: subject() }));
    let compare = Op::ComparePoints(Box::new(ComparePoints {
        subject: subject(),
        point: Point::Start,
        than: Point::End,
    }));
    [visible, compare]
        .into_iter()
        .map(|op| BatchStep { op, when: None })
        .collect()
}

fn visible() -> Raw<()> {
    Raw::Visible(VisibleRead {
        start: (),
        end: (),
        at_text_start: true,
        text: String::new(),
    })
}

fn compare() -> Raw<()> {
    Raw::ComparePoints(Ordering::Less)
}

/// How many reads parse, or why none do.
fn parse(
    next: usize,
    run: (usize, usize),
    reads: Vec<Raw<()>>,
    stopped: bool,
) -> Result<usize, Misread> {
    ProgramReads::parse(&steps(), next, run, reads, stopped).map(|reads| reads.reads.len())
}

#[test]
fn reads_of_their_steps_parse() {
    assert_eq!(parse(0, (0, 1), vec![visible(), compare()], false), Ok(2));
    assert_eq!(parse(1, (1, 1), vec![compare()], false), Ok(1));
}

#[test]
fn a_program_that_stopped_early_answers_fewer_steps() {
    assert_eq!(parse(0, (0, 1), vec![visible()], true), Ok(1));
}

#[test]
fn more_reads_than_steps_do_not_parse() {
    assert_eq!(
        parse(0, (0, 0), vec![visible(), compare()], false),
        Err(Misread::PastLast { reads: 2, steps: 1 })
    );
}

#[test]
fn fewer_reads_than_steps_parse_only_when_the_program_stopped() {
    assert_eq!(
        parse(0, (0, 1), vec![visible()], false),
        Err(Misread::Short { reads: 1, steps: 2 })
    );
}

#[test]
fn a_read_of_another_kind_than_its_step_does_not_parse() {
    assert_eq!(
        parse(0, (0, 1), vec![visible(), visible()], false),
        Err(Misread::OtherKind(1))
    );
}

#[test]
fn steps_that_are_not_the_segments_next_do_not_parse() {
    assert_eq!(
        parse(0, (1, 1), vec![compare()], false),
        Err(Misread::NotNext { first: 1, next: 0 })
    );
    assert_eq!(
        parse(1, (1, 0), vec![], false),
        Err(Misread::NoSuchSteps { first: 1, last: 0 })
    );
    assert_eq!(
        parse(1, (1, 2), vec![compare()], false),
        Err(Misread::NoSuchSteps { first: 1, last: 2 })
    );
}
