//! The readers' tells and answers that Core's rig gives the reducer, and
//! the controls they are about, shared with the tests of Core's shell
//! that drive the real reducer to the same records, so each is built in
//! one place.
//!
//! # What must hold over a whole run
//!
//! Core's rig, scenario replay, and the two checks that this crate's `sim`
//! feature turns on hold these. The two are the world-change check
//! ([`Defect::Carried`](crate::Defect)) and the decide check
//! ([`Defect::DecidedLate`](crate::Defect)).
//!
//! - Every request has exactly one ending, whether a job or a record owns it, and
//!   none outlives its peer or its owner. Every utterance has exactly one too,
//!   spoken or dropped, so once speech is quiet Core awaits none (Claude,
//!   2026-12-04).
//! - A batch cancelled while it runs, or answered after Core let go of it, leaves
//!   no standing request, registration or unsent id at its reader once all is
//!   quiet.
//! - A joining command ends only a caret key's pass, never a record's request.
//! - A read for a live window is sent and answered, and a wait is given up only
//!   when the user has left its window, unless a check or its due ends it.
//! - An id named in an ask is in the held view sent with it. The answer `NotThere`
//!   to an id Core has a reference to means that the application removed the
//!   element, or that the id was lost with an abandoned worker.
//! - Told what Core holds, a reader keeps those ids and no others.
//! - A reader releases COM objects only on its workers and its registration
//!   thread, which may block, and applies nothing an abandoned worker posts.
//! - Core's shell wakes for time only at the reducer's next due, read after each
//!   step, so no wake is timed that nothing acts on.
//! - Core sends a bare `HeldView` once it has stepped a reader's whole window past
//!   the `handled` it last sent, so no reader waits on its window for ever.
//! - The same recording gives the same speech and the same decisions.
//! - With no hung call the queue drains, and with one the front job ends at its due.
//!   The exception is blocking work of Core's own that has started: it ends when it
//!   completes, once the user leaves the focus's window, or, with no focus, at
//!   `HANDLING_DEADLINE`. A hung clipboard owner holds the queue until then, as
//!   NVDA's synchronous copy freezes it (Claude, 2026-12-04).
//! - A job acts on nothing it read before a wait and that changed across it, unless
//!   it reads it again.

use verbatim_model::Role;
use verbatim_model::objects::RuntimeId;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::{Done, Results, StepOutcome};
use verbatim_protocol::peer::message::{Answer, ListenerResult, OutpostResult, Spent};
use verbatim_protocol::peer::walk_answers::{
    ReaderCrossingWalkAnswer, ReaderCrossingWalkEnd, ReaderNodeAnswer,
};
use verbatim_protocol::peer::{
    FromListener, FromOutpost, NodeRef, Outcome, PropertyRead, PropertyReads, PropertySet,
    ReaderChecked, ReaderTold, ReaderUiaFocusTell, RequestNumber, fixtures,
};

use crate::features::{EnteredRead, FocusAloneRead, FocusedRead};

/// A reader's answer of `steps`, in order.
#[must_use]
pub fn answered(steps: impl IntoIterator<Item = StepOutcome>) -> Outcome<Results> {
    let steps = steps.into_iter().collect();
    Outcome::Result(Results { steps })
}

/// What a reader read of a node.
pub type NodeRead = ReaderNodeAnswer<NodeRef>;

/// A walk's answer: `ancestors`, nearest first, ending at `end`, with no
/// window probed on the way. A focus's ancestry is walked with [`EnteredRead`],
/// so an ancestor given as a reader answers [`FocusedRead`] is answered with
/// that set's values ([`entered`]).
#[must_use]
pub fn walk(ancestors: Vec<NodeRead>, end: ReaderCrossingWalkEnd) -> Done {
    let probes = Vec::new();
    Done::Ancestors(ReaderCrossingWalkAnswer {
        nodes: ancestors.into_iter().map(entered).collect(),
        end,
        probes,
    })
}

/// `read`, a focus's as [`control_of`] gives it, as the reader answers the read
/// of an event's object, without what is asked of a focus alone.
///
/// # Panics
///
/// When `read` gives a value of that.
pub fn of_an_event(read: &mut NodeRead) {
    read.values.0.retain(|answer| {
        let alone = FocusAloneRead::PROPERTIES.contains(&answer.id);
        assert!(!alone || answer.value == Ok(None), "asked of a focus alone");
        !alone
    });
}

/// `read`, when it answers [`FocusedRead`], as the reader answers
/// [`EnteredRead`] of the same control: its values of that set, a list's
/// shortcut none since no test's ancestor is a list with one. A value the
/// smaller set does not read must be none, so that no test gives an
/// ancestor a fact its read no longer reads.
///
/// # Panics
///
/// When `read` gives a value the smaller set does not read.
#[must_use]
pub fn entered(mut read: NodeRead) -> NodeRead {
    let set = FocusedRead::PROPERTIES.len();
    let ids: Vec<_> = read.values.0.iter().map(|answer| answer.id).collect();
    if ids.get(..set) != Some(FocusedRead::PROPERTIES) {
        return read;
    }
    let mut given = std::mem::take(&mut read.values.0);
    let identity = given.split_off(set);
    let dropped = given
        .iter()
        .filter(|answer| !EnteredRead::PROPERTIES.contains(&answer.id));
    let valued: Vec<_> = dropped.filter(|answer| answer.value != Ok(None)).collect();
    assert_eq!(
        valued,
        Vec::<&PropertyRead>::new(),
        "a value the ancestry's read does not read"
    );
    given.retain(|answer| EnteredRead::PROPERTIES.contains(&answer.id));
    read.values = answers::<EnteredRead>(given);
    read.values.0.extend(identity);
    read
}

/// What a reader answers a read of the set `S` with: each of `given`, and
/// no value for every other property of the set, in the set's order, so
/// that a test's read is always one the set parses.
///
/// # Panics
///
/// When `given` holds a value the set does not read.
#[must_use]
pub fn answers<S: PropertySet>(given: impl IntoIterator<Item = PropertyRead>) -> PropertyReads {
    let mut given: Vec<_> = given.into_iter().collect();
    let values = S::PROPERTIES.iter().map(|id| {
        let place = given.iter().position(|answer| answer.id == *id);
        place.map_or(
            PropertyRead {
                id: *id,
                value: Ok(None),
            },
            |place| given.remove(place),
        )
    });
    let values = PropertyReads(values.collect());
    assert_eq!(given, [], "values the set does not read");
    values
}

/// A property's answer with a value.
#[must_use]
pub fn has(id: PropertyId, value: PropertyValue) -> PropertyRead {
    let value = Some(value);
    PropertyRead {
        id,
        value: Ok(value),
    }
}

/// The application's control `number`, named after it, as a reader answers
/// its read of [`FocusedRead`]: with `given`, and no value for the rest.
#[must_use]
pub fn control_of(number: u64, given: impl IntoIterator<Item = PropertyRead>) -> PropertyReads {
    let name = has(PropertyId::Name, PropertyValue::Text(format!("c{number}")));
    answers::<FocusedRead>(std::iter::once(name).chain(given))
}

/// The read of control `number`, its `values` then its identity.
#[must_use]
pub fn identified(number: u64, window: u64, values: PropertyReads) -> NodeRead {
    let mut read = fixtures::node_read(number, window, values);
    let runtime_id = RuntimeId(vec![42, runtime(number)]);
    for answer in &mut read.values.0 {
        if answer.id == PropertyId::RuntimeId {
            answer.value = Ok(Some(PropertyValue::RuntimeId(runtime_id.clone())));
        }
    }
    read
}

/// The second part of control `number`'s runtime id.
///
/// # Panics
///
/// When `number` is past an `i32`'s.
#[expect(clippy::expect_used, reason = "a fixture's numbers are small")]
#[must_use]
pub fn runtime(number: u64) -> i32 {
    i32::try_from(number).expect("a small number")
}

/// Control `number` in window `window` as a tell names it: by its token and
/// the runtime id `[42, number]`.
#[must_use]
pub fn element(number: u64, window: u64) -> ReaderTold {
    ReaderTold::Element {
        token: fixtures::sent(number, window),
        runtime_id: fixtures::element_key(&[42, runtime(number)]),
    }
}

/// [`focus_tell`]'s focus.
#[must_use]
pub fn focus_of(number: u64, window: u64, checked: Option<ReaderChecked>) -> ReaderUiaFocusTell {
    ReaderUiaFocusTell {
        element: element(number, window),
        checked: checked.unwrap_or_else(fixtures::checked),
        ..fixtures::focus(number)
    }
}

/// Control `number` in window 1, a `role` in a window of class `class`, as
/// a reader sends its read of the focus.
#[must_use]
pub fn classed(number: u64, role: Role, class: &str, text_pattern: Option<bool>) -> NodeRead {
    let given = [
        has(PropertyId::Role, PropertyValue::Role(role)),
        has(
            PropertyId::WindowClass,
            PropertyValue::Text(class.to_owned()),
        ),
    ];
    let pattern = text_pattern.map(|it| has(PropertyId::HasTextPattern, PropertyValue::Flag(it)));
    identified(
        number,
        1,
        control_of(number, given.into_iter().chain(pattern)),
    )
}

/// What a read of the program's focus reads of it: no property, only its
/// node and identity.
#[must_use]
pub const fn no_properties() -> PropertyReads {
    PropertyReads(Vec::new())
}

/// Control `number` in window `window` as its program finds it focused:
/// read with the node `number + 100`, with its identity and no property.
#[must_use]
pub fn found(number: u64, window: u64) -> NodeRead {
    let mut read = identified(number, window, no_properties());
    read.node = fixtures::node(number.saturating_add(100), window);
    read
}

/// The listener's answer `result` to the request `number`, as it answers a
/// ping or a `Barrier` by itself.
#[must_use]
pub const fn listener_answer(number: RequestNumber, result: ListenerResult) -> FromListener {
    FromListener::Answer(Answer {
        number,
        outcome: Outcome::Result(result),
        spent: Spent::NoWorker,
    })
}

/// An outpost's answer `result` to the request `number`, as it answers a
/// ping or a `Barrier` by itself.
#[must_use]
pub const fn outpost_answer(number: RequestNumber, result: OutpostResult) -> FromOutpost {
    FromOutpost::Answer(Answer {
        number,
        outcome: Outcome::Result(result),
        spent: Spent::NoWorker,
    })
}
