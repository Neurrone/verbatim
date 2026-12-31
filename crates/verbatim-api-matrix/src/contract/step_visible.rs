//! `step Visible` as a remote program.

use verbatim_protocol::peer::batch::{Done, Op, StepOutcome, Visible};

use super::check;
use crate::common::{Api, MockApp};

/// The program reads what is shown of a text whose ends are not, from the start of
/// the first shown range to the end of the last, as the calls do.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn contract() {
    let mut app = MockApp::start(Api::Uia);
    app.apply("fault notes shown_in_part");
    let outcomes = check(&app, |node| vec![Op::from(Visible { subject: node() })]);
    let [StepOutcome::Done(Done::Visible(shown))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert!(!shown.at_text_start, "{shown:?}");
    assert_eq!(shown.text, "lpha line\nbeta line");
}
