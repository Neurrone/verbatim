//! The focus job and the focus's record, one test per row of the core surface
//! design's "Rules per input" and per cell where the states differ
//! (`books/dev/src/reference/crates/verbatim-core-rewrite.md`, "The focus").

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::Checked;
use verbatim_model::peer::batch::{Ancestry, Done, NodeRead, Results, StepOutcome, WalkEnd};
use verbatim_model::peer::window::TellWindow;
use verbatim_model::peer::{
    Id, IdRef, Keeper, NodeWindow, Outcome, ProcessKey, ProgramOf, ServedBy, Tell, Told, fixtures,
    step,
};
use verbatim_model::property::{
    PropertyAnswer, PropertyId, PropertyValue, PropertyValues, RuntimeId,
};
use verbatim_model::tell::Read;

use super::Did;
use super::things::asks;
use super::{APP, OTHER, Rig, ids};
use crate::features::FocusSlot;
use crate::machinery::focus::EntryFields;
use crate::probe::{self, Focused};
use crate::{Decision, Input, NotKept, Peer, Thing};
use verbatim_model::peer::end::{ChildEnd, ReaderEnd};

/// The application's control `number`, named after it, in window `window`,
/// with the runtime id `[42, number]`, as a reader sends its read of
/// [`FocusRead`](crate::features::FocusRead).
pub(super) fn control(number: u64, window: u64) -> NodeRead {
    let name = PropertyAnswer {
        id: PropertyId::Name,
        value: Some(PropertyValue::Text(format!("c{number}"))),
    };
    let none = |id| PropertyAnswer { id, value: None };
    let values = vec![
        name,
        none(PropertyId::Role),
        none(PropertyId::Value),
        none(PropertyId::States),
        none(PropertyId::Description),
        none(PropertyId::WindowClass),
        none(PropertyId::HasTextPattern),
    ];
    identified(number, window, PropertyValues(values))
}

/// The read of control `number`, its `values` then its identity.
pub(super) fn identified(number: u64, window: u64, values: PropertyValues) -> NodeRead {
    let mut read = fixtures::node_read(number, window, values);
    let runtime_id = RuntimeId(vec![42, runtime(number)]);
    for answer in &mut read.values.0 {
        if answer.id == PropertyId::RuntimeId {
            answer.value = Some(PropertyValue::RuntimeId(runtime_id.clone()));
        }
    }
    read
}

/// The second part of control `number`'s runtime id.
fn runtime(number: u64) -> i32 {
    i32::try_from(number).expect("a small number")
}

/// The tell of a UI Automation focus on control `number` of the application,
/// in window `window`, with what the listener `checked`.
fn focus_tell(number: u64, window: u64, checked: Option<Checked>) -> Tell {
    Tell {
        object: Told::Element {
            token: fixtures::sent(number, window),
            runtime_id: RuntimeId(vec![42, runtime(number)]),
        },
        checked,
        ..fixtures::tell(EventKind::UiaFocus, number)
    }
}

/// The listener tells of a focus on control `number` in window `window`.
#[track_caller]
pub(super) fn focuses(rig: &mut Rig, number: u64, window: u64) -> Did {
    let tell = focus_tell(number, window, None);
    rig.heard(tell)
}

/// The listener answers the focus job's read: the element `number` and the
/// ancestors walked, nearest first, to `end`.
#[track_caller]
pub(super) fn hears(
    rig: &mut Rig,
    number: u64,
    window: u64,
    ancestors: &[u64],
    end: WalkEnd,
) -> Did {
    let ancestors = ancestors.iter().map(|each| control(*each, window));
    let ancestry = Ancestry {
        ancestors: ancestors.collect(),
        end,
        probes: Vec::new(),
    };
    let steps = vec![
        StepOutcome::Done(Done::Read(control(number, window))),
        StepOutcome::Done(Done::Ancestors(ancestry)),
    ];
    rig.answer(Peer::Listener, Outcome::Result(Results { steps }))
}

/// The application answers the find: its focused element is control `number`,
/// its node numbered 100 more.
#[track_caller]
pub(super) fn finds(rig: &mut Rig, number: u64, window: u64) -> Did {
    let mut read = identified(number, window, PropertyValues::default());
    read.node = fixtures::sent(number + 100, window);
    let steps = vec![StepOutcome::Done(Done::Read(read))];
    rig.answer(APP, Outcome::Result(Results { steps }))
}

/// A focus on control `number` in window 1, its walk given `ancestors` up to
/// `end`, and the application reporting control `focused`: what Core did.
#[track_caller]
pub(super) fn gains(
    rig: &mut Rig,
    number: u64,
    (ancestors, end): (&[u64], WalkEnd),
    focused: u64,
) -> Did {
    let mut did = focuses(rig, number, 1);
    did.push(hears(rig, number, 1, ancestors, end));
    did.push(finds(rig, focused, 1));
    did
}

/// A rig with the listener and the application up, and nothing focused.
pub(super) fn rig() -> Rig {
    let mut rig = Rig::new();
    rig.listening();
    rig.up(APP);
    rig
}

/// The record, whole, as a test compares it: each field of the commit held,
/// every field of each line entry, and the last focus accepted.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Held {
    pub(super) generation: Option<String>,
    pub(super) detached: bool,
    pub(super) node: Option<Id>,
    /// The focus, then its ancestors.
    pub(super) line: Vec<EntryFields>,
    pub(super) late: Vec<FocusSlot>,
    pub(super) accepted: Option<Id>,
}

#[track_caller]
pub(super) fn held(rig: &mut Rig) -> Held {
    rig.read(|core| {
        let focus = core.focus();
        Held {
            generation: focus.generation().map(|it| format!("{it:?}")),
            detached: focus.detached(),
            node: focus.node().map(|node| node.test_node().id()),
            line: focus.line_fields(),
            late: focus.late(),
            accepted: focus.accepted_id(),
        }
    })
}

/// Nothing was said of a control.
const NEVER_SAID: &str =
    "Reported { name: Never, value: Never, states: Never, description: Never }";

/// Control `number` of window 1, as [`control`] reads it, of a program the
/// listener has not told, with no behaviour; `said` when its focus was
/// announced, which remembers what was read.
pub(super) fn entry(number: u64, said: bool) -> EntryFields {
    let name = format!("Some(\"c{number}\")");
    let reported = if said {
        let was = "value: Was(None), states: Was(StateSet(0)), description: Was(None)";
        format!("Reported {{ name: Was({name}), {was} }}")
    } else {
        NEVER_SAID.to_owned()
    };
    let unread = "role: None, value: None, states: None, description: None";
    EntryFields {
        identity: Some(format!("Identity(Element(RuntimeId([42, {number}])))")),
        window: 1,
        app: "NotRead".to_owned(),
        read: format!("FocusRead {{ fields: FocusReadFields {{ name: {name}, {unread} }} }}"),
        composed: "Composed { plain: Behaviours(0), edit: None }".to_owned(),
        reported,
    }
}

/// What a fixture commit holds of its focus, which nothing was read of.
pub(super) fn fixture_entry() -> EntryFields {
    let unread = "name: None, role: None, value: None, states: None, description: None";
    EntryFields {
        identity: None,
        window: 1,
        app: "NotRead".to_owned(),
        read: format!("FocusRead {{ fields: FocusReadFields {{ {unread} }} }}"),
        composed: "Composed { plain: Behaviours(0), edit: None }".to_owned(),
        reported: NEVER_SAID.to_owned(),
    }
}

/// The record after one commit numbered `generation`, of the line `names`,
/// whose focus was announced and accepted as a UI Automation focus, found
/// as control `found` or not.
pub(super) fn live(generation: u64, found: Option<u64>, names: &[u64]) -> Held {
    let focus = &names[..names.len().min(1)];
    live_said(generation, found, names, focus, focus.first().copied())
}

/// The same, where the controls `said` were announced as the focus, by
/// this commit or an earlier one whose line it kept, and the last focus
/// accepted is control `accepted`.
pub(super) fn live_said(
    generation: u64,
    found: Option<u64>,
    names: &[u64],
    said: &[u64],
    accepted: Option<u64>,
) -> Held {
    let found = found.map(|number| ids(&[number + 100])[0]);
    let line = names
        .iter()
        .map(|number| entry(*number, said.contains(number)));
    Held {
        generation: Some(format!("FocusGeneration({generation})")),
        detached: false,
        node: found,
        line: line.collect(),
        late: Vec::new(),
        accepted: accepted.map(|number| ids(&[number])[0]),
    }
}

/// What the probe's reactions saw, since this was last asked.
#[track_caller]
pub(super) fn reacted(rig: &mut Rig) -> Vec<Focused> {
    rig.read(|core| core.features.probe.take_focused())
}

pub(super) fn entered(number: u64) -> Focused {
    Focused::Entered(Some(format!("c{number}")))
}

pub(super) fn gained(number: u64, found: bool) -> Focused {
    Focused::Gained(Some(format!("c{number}")), found)
}

/// The walk stops at these controls' runtime ids, in order.
pub(super) fn stops_at(numbers: &[u64]) -> String {
    let known = numbers.iter().map(|number| {
        verbatim_model::peer::batch::Known::Runtime(RuntimeId(vec![42, runtime(*number)]))
    });
    format!("{:?}", known.collect::<Vec<_>>())
}

const FOUND: [&str; 4] = [
    "ask Listener Read Ancestors",
    "ask 40 Read",
    "ask 40 Follow",
    "stop all speech",
];

/// A later focus that meets the line: no cut, and the old watch dropped.
pub(super) const JOINED: [&str; 4] = [
    "ask Listener Read Ancestors",
    "ask 40 Read",
    "ask 40 Follow",
    "cancel 40 Withdrawn",
];

/// A focus on control 1 in a window with ancestors 2 and 3, found.
pub(super) fn first(rig: &mut Rig) {
    let did = gains(rig, 1, (&[2, 3], WalkEnd::Top), 1);
    assert_eq!(did, FOUND);
    reacted(rig);
}

#[test]
fn a_first_focus_found_is_watched_cuts_and_enters_every_ancestor() {
    let mut rig = rig();
    assert_eq!(
        held(&mut rig),
        Held {
            generation: None,
            detached: false,
            node: None,
            line: Vec::new(),
            late: Vec::new(),
            accepted: None,
        }
    );
    let did = gains(&mut rig, 1, (&[2, 3], WalkEnd::Top), 1);
    assert_eq!(did, FOUND);
    assert_eq!(rig.until, Some(stops_at(&[])));
    assert_eq!(held(&mut rig), live(1, Some(1), &[1, 2, 3]));
    let outermost_first = [entered(3), entered(2), gained(1, true)];
    assert_eq!(reacted(&mut rig), outermost_first);
}

#[test]
fn a_focus_that_meets_the_line_joins_it_drops_the_old_watch_and_enters_only_what_it_walked() {
    let mut rig = rig();
    first(&mut rig);
    let did = gains(&mut rig, 4, (&[5], WalkEnd::Met(1)), 4);
    assert_eq!(did, JOINED);
    assert_eq!(rig.until, Some(stops_at(&[1, 2, 3])));
    // Met at place 1, control 2: the new line is 4, 5, then 2 and 3.
    assert_eq!(held(&mut rig), live(2, Some(4), &[4, 5, 2, 3]));
    assert_eq!(reacted(&mut rig), [entered(5), gained(4, true)]);
}

#[test]
fn a_focus_inside_the_committed_focus_enters_nothing() {
    let mut rig = rig();
    first(&mut rig);
    let did = gains(&mut rig, 4, (&[], WalkEnd::Met(0)), 4);
    assert_eq!(did, JOINED);
    // The old focus, now an ancestor, keeps what was said of it.
    let kept = live_said(2, Some(4), &[4, 1, 2, 3], &[4, 1], Some(4));
    assert_eq!(held(&mut rig), kept);
    assert_eq!(reacted(&mut rig), [gained(4, true)]);
}

#[test]
fn a_focus_whose_node_is_not_found_is_committed_unfound() {
    let mut rig = rig();
    let did = gains(&mut rig, 1, (&[2], WalkEnd::Top), 1);
    assert_eq!(did, FOUND);
    assert_eq!(reacted(&mut rig), [entered(2), gained(1, true)]);
    // The application reports another element focused, as Start's search
    // results do.
    let did = gains(&mut rig, 4, (&[], WalkEnd::Top), 9);
    let unfound = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "stop all speech",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, unfound);
    assert_eq!(held(&mut rig), live(2, None, &[4]));
    assert_eq!(reacted(&mut rig), [gained(4, false)]);
}

#[test]
fn a_first_focus_not_found_is_committed_unfound() {
    let mut rig = rig();
    let did = gains(&mut rig, 1, (&[2], WalkEnd::Top), 9);
    let unfound = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "stop all speech",
    ];
    assert_eq!(did, unfound);
    assert_eq!(held(&mut rig), live(1, None, &[1, 2]));
    assert_eq!(reacted(&mut rig), [entered(2), gained(1, false)]);
}

/// The request unanswered, the element's read failed, or the element read and
/// its walk failed. The last focus accepted is unchanged too, so the same
/// element is read again, and the listener keeps nothing the job read.
#[test]
fn a_focus_whose_read_fails_leaves_the_record_as_it_was() {
    // What each pass logs, in order.
    let mut each_logged = [
        &["gave up focus after waiting: GaveUp(Unanswered(NotThere))"] as &[&str],
        &["gave up focus after waiting: GaveUp(Step(Failed))"] as &[&str],
        &["gave up focus after waiting: GaveUp(Step(Failed))"] as &[&str],
    ]
    .into_iter();
    let failures: [fn(&mut Rig) -> Did; 3] = [
        |rig| rig.answer(Peer::Listener, Outcome::NotThere),
        |rig| {
            let steps = vec![StepOutcome::Failed, StepOutcome::Failed];
            rig.answer(Peer::Listener, Outcome::Result(Results { steps }))
        },
        |rig| {
            let element = StepOutcome::Done(Done::Read(control(4, 1)));
            let steps = vec![element, StepOutcome::Failed];
            rig.answer(Peer::Listener, Outcome::Result(Results { steps }))
        },
    ];
    for fails in failures {
        let mut rig = rig();
        first(&mut rig);
        let before = held(&mut rig);
        assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
        fails(&mut rig).nothing();
        assert_eq!(held(&mut rig), before);
        assert_eq!(reacted(&mut rig), []);
        // The ping that `kept` sends to learn what the listener keeps.
        assert_eq!(rig.kept(Peer::Listener), ids(&[1]));
        assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
        assert_eq!(rig.until, Some(stops_at(&[1, 2, 3])));
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

#[test]
fn a_focus_whose_find_ends_unanswered_leaves_the_record_as_it_was() {
    let mut rig = rig();
    first(&mut rig);
    let before = held(&mut rig);
    assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
    assert_eq!(hears(&mut rig, 4, 1, &[], WalkEnd::Met(1)), ["ask 40 Read"]);
    rig.answer(APP, Outcome::NotResponding).nothing();
    assert_eq!(held(&mut rig), before);
    assert_eq!(reacted(&mut rig), []);
    assert_eq!(
        rig.decided(),
        ["gave up focus after waiting: GaveUp(Unanswered(NotResponding))"]
    );
}

/// It never has its focus, or is a repeat of the last focus accepted.
#[test]
fn a_focus_that_is_not_accepted_is_dropped_unread() {
    let unfocused = Checked {
        probe: None,
        keyboard_focus: Some(Read::Answered(false)),
        kept: std::iter::empty().collect(),
    };
    let repeated = Checked {
        probe: None,
        keyboard_focus: None,
        kept: [(fixtures::sent(1, 1), Read::Answered(true))]
            .into_iter()
            .collect(),
    };
    for (number, checked) in [(4, unfocused), (1, repeated)] {
        let mut rig = rig();
        first(&mut rig);
        let before = held(&mut rig);
        let tell = focus_tell(number, 1, Some(checked));
        assert_eq!(rig.heard(tell), [""; 0], "{number}");
        assert_eq!(held(&mut rig), before);
        assert_eq!(reacted(&mut rig), []);
    }
}

/// Tab, then a quick Shift+Tab: the focus returns to the last focus accepted
/// while the newer one is still read. NVDA judges the repeat against the
/// last focus queued, the newer one (`UIAHandler/__init__.py` 902 to 917), so
/// it queues the return and says it; the focus job judges it at its turn,
/// when the newer one is accepted, and reads it.
#[test]
fn a_return_to_the_last_focus_accepted_behind_a_newer_focus_is_said() {
    let mut rig = rig();
    first(&mut rig);
    assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
    let still = Checked {
        probe: None,
        keyboard_focus: None,
        kept: [(fixtures::sent(1, 1), Read::Answered(true))]
            .into_iter()
            .collect(),
    };
    let back = focus_tell(1, 1, Some(still));
    rig.heard(back).nothing();
    assert_eq!(hears(&mut rig, 4, 1, &[], WalkEnd::Met(1)), ["ask 40 Read"]);
    let next = [
        "ask 40 Follow",
        "ask Listener Read Ancestors",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(finds(&mut rig, 4, 1), next);
    assert_eq!(hears(&mut rig, 1, 1, &[], WalkEnd::Met(1)), ["ask 40 Read"]);
    assert_eq!(finds(&mut rig, 1, 1), JOINED[2..]);
    assert_eq!(held(&mut rig), live(3, Some(1), &[1, 2, 3]));
    assert_eq!(reacted(&mut rig), [gained(4, true), gained(1, true)]);
}

/// A question about a node of a reader whose pipe is closed is answered
/// as about a node not there, the same while its child has not exited and
/// once it has; a question about its program waits for the next run.
#[test]
fn a_question_about_a_node_of_a_closed_reader_is_not_there_before_and_after_its_exit() {
    let mut rig = rig();
    first(&mut rig);
    let node = rig
        .read(|core| core.focus().node())
        .expect("the focus was found");
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    let about = Thing::from(node.test_node());
    assert_eq!(asks(&mut rig, about.clone()), ["say Err(NotThere)"]);
    let program = super::at(APP, 1);
    let waits = asks(&mut rig, Thing::from(&program));
    assert_eq!(waits, ["say Err(ReaderEnded)"]);
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    rig.step(Input::Exited(outpost, closed)).nothing();
    let runs = ["open 40", "launch Outpost"];
    assert_eq!(rig.pass(std::time::Duration::ZERO), runs);
    assert_eq!(asks(&mut rig, about), ["say Err(NotThere)"]);
    assert_eq!(
        rig.decided(),
        [
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn the_end_of_the_focuss_reader_detaches_it_and_keeps_its_line() {
    let mut rig = rig();
    first(&mut rig);
    keeps_a_call(&mut rig);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
    let detached = Held {
        detached: true,
        node: None,
        ..live(1, None, &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), detached);
    // The focus's watch and the late call were the application's.
    assert_eq!(rig.woke(), [probe::Woke::Unanswered(ended())]);
    assert_eq!(
        rig.decided(),
        [
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn after_a_detach_a_focus_in_the_same_window_meets_the_kept_ancestors() {
    let mut rig = rig();
    first(&mut rig);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
    // The new outpost reports another element focused, so the focus stays
    // detached.
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    finds(&mut rig, 9, 1).nothing();
    let did = gains(&mut rig, 4, (&[], WalkEnd::Met(1)), 4);
    assert_eq!(rig.until, Some(stops_at(&[1, 2, 3])));
    assert_eq!(
        did,
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow"
        ]
    );
    assert_eq!(held(&mut rig), live(2, Some(4), &[4, 2, 3]));
    assert_eq!(reacted(&mut rig), [gained(4, true)]);
    assert_eq!(
        rig.decided(),
        [
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The focus's outpost ends and is run again, and the new outpost is up.
fn rerun(rig: &mut Rig) {
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
}

/// The user stays in one field across its outpost's end: the new outpost
/// reports it focused, and the focus is live again under a new commit's
/// number, watched, with nothing said (`docs/design/protocol.md`, change 1,
/// sequence 23).
#[test]
fn a_detached_focus_is_attached_again_silently_at_its_programs_new_outpost() {
    let mut rig = rig();
    first(&mut rig);
    rerun(&mut rig);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    assert_eq!(finds(&mut rig, 1, 1), ["ask 40 Follow"]);
    assert_eq!(held(&mut rig), live(2, Some(1), &[1, 2, 3]));
    assert_eq!(reacted(&mut rig), []);
    assert_eq!(rig.read(|core| core.focus().kept_ids()), [None, None]);
    assert_eq!(
        rig.decided(),
        [
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The focus's outpost ends while the focus job asks it for its focus: the
/// focus is committed with no node, as its reader ended, and its program's
/// new outpost attaches it again silently, as it does a focus detached
/// after its commit.
#[test]
fn a_focus_committed_as_its_outpost_ends_is_attached_at_the_new_outpost() {
    let mut rig = rig();
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let walked = hears(&mut rig, 1, 1, &[2, 3], WalkEnd::Top);
    assert_eq!(walked, ["ask 40 Read"]);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone", "stop all speech"]
    );
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
    let detached = Held {
        detached: true,
        node: None,
        ..live(1, None, &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), detached);
    // The commit is told as any is.
    assert_eq!(
        reacted(&mut rig),
        [entered(3), entered(2), gained(1, false)]
    );
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    assert_eq!(finds(&mut rig, 1, 1), ["ask 40 Follow"]);
    assert_eq!(held(&mut rig), live(2, Some(1), &[1, 2, 3]));
    // Attached silently.
    assert_eq!(reacted(&mut rig), []);
    assert_eq!(
        rig.decided(),
        ["ended 40 6", "exited 6 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// Another element focused, or a read that fails, leaves the focus detached.
#[test]
fn a_detached_focus_another_element_replaced_stays_detached() {
    // What each pass logs, in order.
    let mut each_logged = [
        &[
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)",
        ] as &[&str],
        &[
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)",
        ] as &[&str],
    ]
    .into_iter();
    let mut each_ended = [
        &["40 Deliberate(PipeClosed)"] as &[&str],
        &["40 Deliberate(PipeClosed)"] as &[&str],
    ]
    .into_iter();
    let detached = Held {
        detached: true,
        node: None,
        ..live(1, None, &[1, 2, 3])
    };
    for answered in [Some(4), None] {
        let mut rig = rig();
        first(&mut rig);
        rerun(&mut rig);
        assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
        match answered {
            Some(other) => finds(&mut rig, other, 1).nothing(),
            None => rig.answer(APP, Outcome::NotThere).nothing(),
        }
        assert_eq!(held(&mut rig), detached, "{answered:?}");
        assert_eq!(reacted(&mut rig), [], "{answered:?}");
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
        assert_eq!(rig.ended(), each_ended.next().expect("a pass"));
    }
}

/// `window`, as a window of the other application.
fn of_other(mut window: NodeWindow) -> NodeWindow {
    window.process = ServedBy::Process(ProcessKey::Run(OTHER.run()));
    window.program = ProgramOf::Owner(fixtures::program(OTHER.run()));
    window
}

/// The same control as control 1, with its runtime id, in the other
/// application's window 5, read with the node `number`: as the listener
/// reads it, or, with no other property, as its program finds it focused.
fn other_control(number: u64, found: bool) -> NodeRead {
    let mut read = if found {
        identified(1, 5, PropertyValues::default())
    } else {
        control(1, 5)
    };
    read.window = of_other(read.window);
    read.node = IdRef::sent(Id::mint(Keeper::Root, number), Some(read.window.clone()));
    read
}

/// The listener tells of a UI Automation focus on [`other_control`], by
/// the token 7, while the reattach job waits at the front: the focus job
/// runs once the reattach job's question is withdrawn at the handling
/// deadline, and the listener and the other application answer its reads,
/// with no ancestors.
fn focuses_the_other(rig: &mut Rig) -> Did {
    let mut tell = fixtures::tell(EventKind::UiaFocus, 7);
    let window = of_other(fixtures::window(5));
    tell.object = Told::Element {
        token: IdRef::sent(Id::mint(Keeper::Root, 7), Some(window)),
        runtime_id: RuntimeId(vec![42, 1]),
    };
    tell.process = ProcessKey::Run(OTHER.run());
    tell.window = fixtures::window_of_class(5, "RAIL_WINDOW");
    if let TellWindow::Found(facts) = &mut tell.window {
        for facet in [&mut facts.window, &mut facts.root, &mut facts.root_owner] {
            facet.process = Some(OTHER.run().pid);
        }
    }
    rig.heard(tell).nothing();
    let mut did = rig.pass(verbatim_model::HANDLING_DEADLINE);
    let ancestry = Ancestry {
        ancestors: Vec::new(),
        end: WalkEnd::Top,
        probes: Vec::new(),
    };
    let steps = vec![
        StepOutcome::Done(Done::Read(other_control(7, false))),
        StepOutcome::Done(Done::Ancestors(ancestry)),
    ];
    let read = Outcome::Result(Results { steps });
    did.push(rig.answer(Peer::Listener, read));
    let steps = vec![StepOutcome::Done(Done::Read(other_control(101, true)))];
    did.push(rig.answer(OTHER, Outcome::Result(Results { steps })));
    did
}

/// A focus told while the reattach job waits commits only once the job's
/// question is withdrawn, which ends the job: the outpost's late answer,
/// though it reads the element the focus holds once it is detached again,
/// changes nothing. The job holds the front from its read of the focus to
/// its answer, so no commit comes between them.
#[test]
fn a_reattach_answered_after_another_commit_changes_nothing() {
    let mut rig = rig();
    rig.up(OTHER);
    first(&mut rig);
    rerun(&mut rig);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    let committed = [
        "ask Listener Read Ancestors",
        "cancel 40 Withdrawn",
        "ask 50 Read",
        "ask 50 Follow",
        "stop all speech",
    ];
    assert_eq!(focuses_the_other(&mut rig), committed);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(OTHER))),
        ["close gone"]
    );
    let reruns = ["open 50", "launch Outpost"];
    assert_eq!(rig.pass(std::time::Duration::ZERO), reruns);
    let detached = held(&mut rig);
    assert!(detached.detached);
    rig.late();
    finds(&mut rig, 1, 1).nothing();
    assert_eq!(held(&mut rig), detached);
    assert_eq!(
        rig.decided(),
        [
            "ended 40 6",
            "watch 12 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)",
            "ended 50 8",
            "watch 27 ended Unanswered(ReaderEnded)",
            "exited 8 Deliberate(PipeClosed)",
            "late 15"
        ]
    );
    assert_eq!(
        rig.ended(),
        ["40 Deliberate(PipeClosed)", "50 Deliberate(PipeClosed)"]
    );
}

#[test]
fn the_end_of_another_reader_leaves_the_focus_as_it_was() {
    // What each pass logs, in order.
    let mut each_logged = [
        &["ended Listener 2", "exited 2 Deliberate(PipeClosed)"] as &[&str],
        &["ended 50 8", "exited 8 Deliberate(PipeClosed)"] as &[&str],
    ]
    .into_iter();
    let mut each_ended = [&[], &["50 Deliberate(PipeClosed)"] as &[&str]].into_iter();
    // The reader that ends, and how it is run again.
    let readers: [(Peer, &[&str]); 2] = [
        (Peer::Listener, &["launch Listener"]),
        (OTHER.peer(), &["open 50", "launch Outpost"]),
    ];
    for (ends, serves) in readers {
        let mut rig = rig();
        rig.up(OTHER);
        first(&mut rig);
        let before = held(&mut rig);
        assert_eq!(
            rig.step(Input::PipeEnded(rig.generation(ends))),
            ["close gone"],
            "{ends:?}"
        );
        let passed = rig.pass(std::time::Duration::ZERO);
        assert_eq!(passed, serves, "{ends:?}");
        assert_eq!(held(&mut rig), before, "{ends:?}");
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
        assert_eq!(rig.ended(), each_ended.next().expect("a pass"));
    }
}

#[test]
fn the_end_of_the_readers_run_leaves_an_unfound_focus_as_it_was() {
    let mut rig = rig();
    let did = gains(&mut rig, 1, (&[2], WalkEnd::Top), 9);
    assert_eq!(
        did,
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "stop all speech"
        ]
    );
    let before = held(&mut rig);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
    assert_eq!(held(&mut rig), before);
    assert_eq!(
        rig.decided(),
        ["ended 40 6", "exited 6 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// Has the probe call the focus, and keep the call for it.
fn keeps_a_call(rig: &mut Rig) {
    assert_eq!(
        rig.does(|cx| {
            let focus = cx.read(|core| core.focus().node()).expect("a focus");
            let mut asked = focus.plan();
            asked.about(|subject| step::Activate { subject });
            cx.call_focus(asked, probe::answered)
                .keep_for(FocusSlot::Probe);
        }),
        ["ask 40 Activate"]
    );
}

fn ended() -> verbatim_model::peer::NotRead {
    verbatim_model::peer::NotRead::Unanswered(verbatim_model::peer::Unanswered::ReaderEnded)
}

#[test]
fn a_late_result_for_the_focus_is_kept_until_another_object_is_committed() {
    let mut rig = rig();
    first(&mut rig);
    keeps_a_call(&mut rig);
    let kept = Held {
        late: vec![FocusSlot::Probe],
        ..live(1, Some(1), &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), kept);
    // The same object again keeps it.
    let did = gains(&mut rig, 1, (&[], WalkEnd::Met(1)), 1);
    assert_eq!(did, JOINED);
    let again = Held {
        late: vec![FocusSlot::Probe],
        ..live(2, Some(1), &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), again);
    let did = gains(&mut rig, 4, (&[], WalkEnd::Met(1)), 4);
    let dropped = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "cancel 40 Withdrawn Withdrawn",
    ];
    assert_eq!(did, dropped);
    assert_eq!(held(&mut rig), live(3, Some(4), &[4, 2, 3]));
    assert_eq!(rig.woke(), []);
}

#[test]
fn a_late_result_for_an_older_commit_is_dropped_and_logged() {
    let mut rig = rig();
    first(&mut rig);
    assert_eq!(
        rig.does(|cx| {
            let older = cx.read(|core| core.focus().node()).expect("a focus");
            cx.change(|core| core.commit_focus_fixture(None, fixtures::window(1)));
            let mut asked = older.plan();
            asked.about(|subject| step::Activate { subject });
            cx.call_focus(asked, probe::answered)
                .keep_for(FocusSlot::Probe);
        }),
        ["ask 40 Activate", "cancel 40 Withdrawn Withdrawn"]
    );
    // The old watch and the late call, cancelled together.
    assert_eq!(
        rig.decided(),
        super::lines(&[Decision::NotFocused(NotKept::Late(FocusSlot::Probe))])
    );
    // A fixture commit leaves the last focus accepted as it was.
    let fixture = Held {
        node: None,
        line: vec![fixture_entry()],
        accepted: ids(&[1]).first().copied(),
        ..live(2, None, &[])
    };
    assert_eq!(held(&mut rig), fixture);
}

/// The detach is the peers' job, behind the job that asked, so the handle is
/// carried out of it, as no feature may.
#[test]
fn a_late_result_for_a_detached_focus_is_dropped_and_logged() {
    let mut rig = rig();
    first(&mut rig);
    let focus = rig.read(|core| core.focus().node());
    let focus = focus.expect("a focus");
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    // The application's reader is run again at once.
    let serves = ["open 40", "launch Outpost"];
    assert_eq!(rig.pass(std::time::Duration::ZERO), serves);
    let detached = Held {
        detached: true,
        node: None,
        ..live(1, None, &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), detached);
    // The question waits for the reader.
    rig.does(move |cx| {
        let mut asked = focus.plan();
        asked.about(|subject| step::Activate { subject });
        cx.call_focus(asked, probe::answered)
            .keep_for(FocusSlot::Probe);
    })
    .nothing();
    assert_eq!(
        rig.decided(),
        [
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)",
            "not focused Late(Probe)"
        ]
    );
    assert_eq!(held(&mut rig), detached);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn an_item_of_the_focuss_watch_is_its_features_job() {
    let mut rig = rig();
    first(&mut rig);
    let watch = rig.last(APP);
    let tell = fixtures::tell(EventKind::ValueChange, 7);
    rig.followed(APP, watch, tell).nothing();
    let watched = rig.read(|core| {
        let watched = core.features.probe.watched().iter();
        let watched = watched.map(|item| (item.at(), item.kind(), item.payload().clone()));
        watched.collect::<Vec<_>>()
    });
    let item = (
        verbatim_model::peer::Time(0),
        EventKind::ValueChange,
        verbatim_model::tell::Payload::None,
    );
    assert_eq!(watched, [item]);
}

/// A fixture commit leaves the last focus accepted empty, so the walk stops
/// nowhere, and a return to the committed focus's window cuts and enters it.
#[test]
fn after_a_fixture_commit_the_walk_is_given_no_stops() {
    let mut rig = rig();
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1)))
        .nothing();
    let fixture = Held {
        node: None,
        line: vec![fixture_entry()],
        ..live(1, None, &[])
    };
    assert_eq!(held(&mut rig), fixture);
    let did = gains(&mut rig, 1, (&[2], WalkEnd::Top), 1);
    assert_eq!(did, FOUND);
    assert_eq!(rig.until, Some(stops_at(&[])));
    assert_eq!(held(&mut rig), live(2, Some(1), &[1, 2]));
    assert_eq!(reacted(&mut rig), [entered(2), gained(1, true)]);
}

/// So a fixture's handle is refused once a real commit follows it.
#[test]
fn each_commit_is_numbered_one_more_than_the_last() {
    let mut rig = rig();
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1)))
        .nothing();
    first(&mut rig);
    assert_eq!(held(&mut rig), live(2, Some(1), &[1, 2, 3]));
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
    let detached = Held {
        detached: true,
        node: None,
        ..live(2, None, &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), detached);
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1)))
        .nothing();
    let fixture = Held {
        node: None,
        line: vec![fixture_entry()],
        accepted: ids(&[1]).first().copied(),
        ..live(3, None, &[])
    };
    assert_eq!(held(&mut rig), fixture);
    assert_eq!(
        rig.decided(),
        [
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The listener keeps the last focus accepted's element, and nothing it read
/// for the job.
#[test]
fn the_listener_keeps_the_last_focus_accepteds_element_alone() {
    let mut rig = rig();
    first(&mut rig);
    assert_eq!(rig.kept(Peer::Listener), ids(&[1]));
    assert_eq!(
        gains(&mut rig, 4, (&[], WalkEnd::Met(1)), 4),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "cancel 40 Withdrawn"
        ]
    );
    assert_eq!(rig.kept(Peer::Listener), ids(&[4]));
}

/// Its node is the program's focus only when both have an identity and they
/// are the same object.
#[test]
fn a_focus_has_a_node_only_if_the_focused_element_is_its_own() {
    let unnamed = |number| fixtures::node_read(number, 1, PropertyValues::default());
    let found = |number| identified(number, 1, PropertyValues::default());
    let cases = [
        (true, Some(found(1)), true),
        (true, Some(found(2)), false),
        (true, Some(unnamed(1)), false),
        (false, Some(found(1)), false),
        (false, Some(unnamed(1)), false),
    ];
    for (identified_read, focused, has_node) in cases {
        let mut rig = rig();
        assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
        let mut element = control(1, 1);
        if !identified_read {
            let id = PropertyId::RuntimeId;
            let each = element.values.0.iter_mut().filter(|answer| answer.id == id);
            each.for_each(|answer| answer.value = None);
        }
        let steps = vec![
            StepOutcome::Done(Done::Read(element)),
            StepOutcome::Done(Done::Ancestors(Ancestry {
                ancestors: Vec::new(),
                end: WalkEnd::Top,
                probes: Vec::new(),
            })),
        ];
        assert_eq!(
            rig.answer(Peer::Listener, Outcome::Result(Results { steps })),
            ["ask 40 Read"]
        );
        let mut read = focused.expect("a read");
        read.node = fixtures::sent(101, 1);
        let steps = vec![StepOutcome::Done(Done::Read(read))];
        let label = format!("{identified_read} {has_node}");
        // A focus with a node is watched.
        let watched = has_node.then_some("ask 40 Follow");
        let did: Vec<_> = watched.into_iter().chain(["stop all speech"]).collect();
        let found = rig.answer(APP, Outcome::Result(Results { steps }));
        assert_eq!(found, did, "{label}");
        let found = has_node.then_some(1);
        let mut expected = live(1, found, &[1]);
        if !identified_read {
            expected.line[0].identity = None;
        }
        assert_eq!(held(&mut rig), expected, "{label}");
    }
}
