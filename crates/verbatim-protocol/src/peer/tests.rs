//! Tests of the messages' encoding and parse.

mod fields;
mod identity;
mod messages;
mod plans;
mod references;
mod set;
mod steps;
mod typed;
mod walks;

use super::batch::{self, Done, Malformed, StepOutcome};
use super::fixtures::node_read;
use super::plan::Asks;
use super::set::{property_set, props};
use super::*;

use verbatim_model::property::{PropertyId, PropertyValue};

property_set! {
    /// What the tests read.
    struct Named, NamedFields { name: props::Name }
}

fn name(text: &str) -> PropertyReads {
    PropertyReads(vec![PropertyRead {
        id: PropertyId::Name,
        value: Ok(Some(PropertyValue::Text(text.to_owned()))),
    }])
}

/// A step's failure, as a reader answers one whose call timed out.
const FAILED: Failure = Failure::Call(AppFailure::TimedOut);

fn read() -> StepOutcome {
    StepOutcome::Done(Done::Read(node_read(7, 1, name("Save"))))
}

fn encoded(message: &impl serde::Serialize) -> String {
    serde_json::to_string(message).unwrap()
}

/// A request's answer, as its parse gives it.
fn answer_to<A: Asks>(
    asked: A,
    answer: Answer<batch::Results>,
) -> Result<Result<A::Answer, A::Failure>, Malformed> {
    answer_telling(asked, answer, Box::new(|| panic!("a misread")))
}

/// The same, which tells `misread` of one.
fn answer_telling<A: Asks>(
    asked: A,
    answer: Answer<batch::Results>,
    misread: Misread,
) -> Result<Result<A::Answer, A::Failure>, Malformed> {
    let prepared = asked.prepare();
    let Outcome::Result(results) = answer.outcome else {
        panic!("a result");
    };
    let mut objects = HeldObjects::of(PeerGeneration(fixtures::request(2)));
    (prepared.into_batch().1)(results, misread, &mut objects.holding(None))
}
