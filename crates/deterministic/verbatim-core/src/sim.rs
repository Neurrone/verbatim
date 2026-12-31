//! The readers' tells and answers that Core's rig gives the reducer, the
//! controls they are about, and the keys pressed, shared with the tests of Core's shell
//! that drive the real reducer to the same records, so each is built in
//! one place.
//!
//! # What is checked over a whole run
//!
//! These checks judge a whole sequence, whatever its test is about.
//!
//! Core's rig, over each scripted sequence:
//!
//! - The test reads every effect, every decision and every outpost's ending, and
//!   expects every defect.
//! - No wake is in the past, and none is one that nothing acts on.
//! - No request is asked twice, and an answer to one that has ended comes only
//!   where the test says so.
//! - An object named to a peer is in the held view sent with the message, and
//!   Core names none that it let the peer release.
//!
//! This crate's `sim` feature, in the rig and in scenario replay:
//!
//! - A job acts on nothing that it read before a wait and that changed across it,
//!   unless it reads it again ([`Defect::Carried`](crate::Defect)).
//! - A job decides only at its first turn, where it says that it does
//!   ([`Defect::DecidedLate`](crate::Defect)).
//!
//! Scenario replay (`verbatim-scenario-replay`), over each recording:
//!
//! - Neither Core nor a reader finds a defect of its own.
//! - Told what Core holds, a reader keeps those objects and no others (`leaks`).
//! - No utterance is left without an ending once a later one was heard
//!   (`commands`).
//! - Asked to restore Core and the readers from their saved forms at each quiet
//!   turn, a second replay says and answers what the first did (`checks`).

use verbatim_model::KeySeq;
use verbatim_model::Role;
use verbatim_model::objects::RuntimeId;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::stroke::{HeldStroke, SentTransition, Stroke};
use verbatim_protocol::peer::batch::{Done, Results, StepOutcome};
use verbatim_protocol::peer::message::{Answer, ListenerResult, OutpostResult, Spent};
use verbatim_protocol::peer::walk_answers::{
    ReaderCrossingWalkAnswer, ReaderCrossingWalkEnd, ReaderNodeAnswer,
};
use verbatim_protocol::peer::{
    FromListener, FromOutpost, NodeRef, Outcome, PropertyRead, PropertyReads, PropertySet,
    ReaderChecked, ReaderTold, ReaderUiaFocusTell, RequestNumber, Time, fixtures,
};

use crate::commands::Resolved;
use crate::features::{EnteredRead, FocusAloneRead, FocusedRead};
use crate::probe::Job;
use crate::{Goes, Input, KeySpeech, Press};

/// The stroke of the key `vk`.
const fn stroke(vk: u16) -> Stroke {
    Stroke {
        vk,
        scan_code: 0,
        extended: false,
        sequence: 0,
    }
}

/// A key press, of which a test names the parts it is about: the rest are of a first
/// press that no key is held for, of no modifier, which leaves speech alone.
pub(crate) struct Key {
    /// Its number.
    number: u64,
    goes: Goes,
    at: Time,
    speech: KeySpeech,
    modifier: bool,
}

impl Key {
    pub(crate) const fn at(at: Time) -> Self {
        Self {
            number: 1,
            goes: Goes::NOT_NOW,
            at,
            speech: KeySpeech::Untouched,
            modifier: false,
        }
    }

    pub(crate) fn number(self, number: u64) -> Self {
        Self { number, ..self }
    }

    pub(crate) fn goes(self, goes: Goes) -> Self {
        Self { goes, ..self }
    }

    pub(crate) fn speech(self, speech: KeySpeech) -> Self {
        Self { speech, ..self }
    }

    #[cfg(test)]
    pub(crate) fn modifier(self, modifier: bool) -> Self {
        Self { modifier, ..self }
    }

    pub(crate) fn press(self) -> Press {
        Press::new(
            KeySeq::new(self.number),
            self.goes,
            self.at,
            self.speech,
            self.modifier,
        )
    }
}

/// The press of the key `key` at `at`, which the hook held: a caret key, which
/// cuts speech.
pub(crate) fn held(key: u16, at: Time) -> Press {
    let held = HeldStroke {
        stroke: stroke(key),
        modifiers: Vec::new(),
    };
    Key::at(at)
        .number(u64::from(key))
        .goes(Goes::held(held))
        .speech(KeySpeech::Cancels)
        .press()
}

/// The press or release of the key `vk`, which the hook deferred.
pub(crate) fn deferred(vk: u16, pressed: bool) -> Input {
    Input::Deferred {
        stroke: stroke(vk),
        pressed,
        key: pressed.then(|| KeySeq::new(u64::from(vk))),
    }
}

/// A press at `at` that no key is held for, which runs `job`.
#[must_use]
pub fn unheld(job: Job, at: Time) -> Input {
    let press = Key::at(at).number(9).press();
    Input::Pressed(press, Resolved::Runs(job.into()))
}

/// Down, which the hook held at `at`, whose job ends only long after the test,
/// then Control's press and release, deferred behind it; and those three as
/// Core has them unsent then, in order.
#[must_use]
pub fn unsent_keys(at: Time) -> ([Input; 3], [SentTransition; 3]) {
    const DOWN: u16 = 0x28;
    const CONTROL: u16 = 0x11;
    let waits = Job::new("waits", |mut cx| async move {
        cx.sleep(std::time::Duration::from_mins(1)).await;
        Ok(())
    });
    let inputs = [
        Input::Pressed(held(DOWN, at), Resolved::Runs(waits.into())),
        deferred(CONTROL, true),
        deferred(CONTROL, false),
    ];
    let control = |pressed| SentTransition::Deferred {
        stroke: stroke(CONTROL),
        pressed,
    };
    let down = SentTransition::Held(HeldStroke {
        stroke: stroke(DOWN),
        modifiers: Vec::new(),
    });
    (inputs, [down, control(true), control(false)])
}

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

/// That a control is in a window of class `class`.
#[must_use]
pub fn in_window_of(class: &str) -> PropertyRead {
    let window = fixtures::raw_window(class);
    has(PropertyId::RawWindow, PropertyValue::RawWindow(window))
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
        in_window_of(class),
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

/// The listener's word of `tell`, judged by the first rules.
#[must_use]
pub fn judged(
    tell: verbatim_protocol::peer::ListenerTell,
) -> verbatim_protocol::peer::FromListener {
    verbatim_protocol::peer::FromListener::Event {
        rules: verbatim_rule_types::RulesGeneration::FIRST,
        tell: Box::new(tell),
    }
}
