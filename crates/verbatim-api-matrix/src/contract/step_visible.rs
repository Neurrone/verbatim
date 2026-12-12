//! `step Visible` as a remote program.

use verbatim_protocol::peer::batch::{Done, Op, StepOutcome, Visible};

use super::check;
use crate::common::{Api, MockApp};

/// The program reads what is shown of the text as the calls do.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn contract() {
    let app = MockApp::start(Api::Uia);
    let outcomes = check(&app, |node| vec![Op::from(Visible { subject: node() })]);
    let [StepOutcome::Done(Done::Visible(shown))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert!(shown.at_text_start, "{shown:?}");
}
