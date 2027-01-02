//! The lists of an event and the three calls that run one inside another.
//! A test has the probe's entry, last in each list, run its script.

mod changes;
mod lists;
mod notifications;
mod raised;
mod values;

use verbatim_protocol::peer::{DesktopElement, Unanswered, fixtures};

use super::rig::Rig;
use crate::probe::{self, EntryScript, Why};
use crate::{Because, Decision, GaveUp, On, Outcome, Start, Verdict};

pub(super) use values::{property_now, property_read, states_now};

/// A rig with the listener up, and the scripts the probe's entries run.
pub(super) fn rig(scripts: &[EntryScript]) -> Rig {
    let rig = Rig::listening_with(&[]);
    probe::script(scripts.iter().copied());
    rig
}

/// What the lists ran since this was last asked.
fn ran(rig: &mut Rig) -> Vec<Decision> {
    std::mem::take(&mut rig.ran)
}

fn entry(event: u32, entry: &'static str, outcome: Outcome) -> Decision {
    Decision::Entry {
        event,
        entry,
        outcome,
    }
}

fn passed(event: u32, name: &'static str) -> Decision {
    entry(event, name, Outcome::Verdict(Verdict::Pass))
}

/// The probe's entry of event `event` passed.
fn probe_passed(event: u32) -> Decision {
    passed(event, "probe::scripted")
}

/// A told event's list from the top, with no hook loaded.
fn top(event: u32) -> [Decision; 2] {
    [passed(event, "hooks"), probe_passed(event)]
}

/// An event's element that its reader keeps nothing for.
pub(super) fn unkept() -> On {
    let runtime_id = fixtures::element_key(&[42, 1]);
    let program = verbatim_protocol::peer::AppName::NotRead;
    let element = DesktopElement::Unkept {
        runtime_id,
        program,
    };
    On::Element(crate::EventObject::Followed(element.identity()))
}

/// The log's kind of control of an event about an event's object.
pub(super) fn element() -> std::mem::Discriminant<On> {
    std::mem::discriminant(&unkept())
}

fn runs(event: u32, inside: u32, kind: &'static str, start: Start) -> Decision {
    Decision::Runs {
        event,
        inside: Some(inside),
        kind,
        on: element(),
        start,
    }
}

fn scripted() -> Because {
    Because::Probe(Why::Scripted)
}

fn gone() -> GaveUp {
    Unanswered::NotThere.into()
}
