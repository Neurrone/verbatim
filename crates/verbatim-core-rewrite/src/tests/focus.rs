//! The focus job and the focus's record, one test per row of the core surface
//! design's "Rules per input" and per cell where the states differ
//! (`books/dev/src/reference/crates/verbatim-core-rewrite.md`, "The focus").

use verbatim_model::objects::RuntimeId;
use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::PropertyReads;
use verbatim_protocol::peer::batch::{Done, NodeRead, StepOutcome, WalkEnd};
use verbatim_protocol::peer::{Checked, ListenerTell, NoAnswer, UiaFocusTell};
use verbatim_protocol::peer::{
    Id, Keeper, NodeRef, NodeWindow, Outcome, ProcessKey, ProgramOf, ServedBy, TokenRef, Told,
    UiaNodeRef, fixtures, step,
};

use super::things::asks;
use super::{
    APP, FOUND, OTHER, Rig, control, finds, first, focus_tell, focuses, gains, hears, identified,
    ids, joined, reacted, runtime,
};
use super::{Did, TIMED_OUT};
use crate::features::FocusSlot;
use crate::machinery::focus::EntryFields;
use crate::probe::{self, Focused};
use crate::{Decision, Input, NotKept, Peer, Thing};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};

/// The record, whole, as a test compares it: each field of the commit held,
/// every field of each line entry, and the last queued focus's element.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Held {
    pub(super) generation: Option<String>,
    pub(super) detached: bool,
    pub(super) node: Option<Id>,
    /// The focus, then its ancestors.
    pub(super) line: Vec<EntryFields>,
    pub(super) late: Vec<FocusSlot>,
    pub(super) queued: Option<Id>,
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
            queued: core.queue.last_focus().element_id(),
        }
    })
}

/// Nothing was said of a control.
const NEVER_SAID: &str =
    "Reported { name: Never, value: Never, states: Never, description: Never }";

/// Control `number` of window 1, as [`control`] reads it, of a program the
/// listener has not told, with no behaviour; `said` when its focus was
/// announced, which remembers what was read; read as the focus when
/// `focus`, else as an entered ancestor.
pub(super) fn entry(number: u64, said: bool, focus: bool) -> EntryFields {
    let name = format!("Some(\"c{number}\")");
    let reported = if said {
        let was = "value: Was(None), states: Was(StateSet(0)), description: Was(None)";
        format!("Reported {{ name: Was(Some(Name(Read(\"c{number}\")))), {was} }}")
    } else {
        NEVER_SAID.to_owned()
    };
    let unread = format!(
        "role: Ok(None), value: Ok(None), states: Ok(None), description: Ok(None), {PRESENTATION}"
    );
    EntryFields {
        identity: Some(format!(
            "Identity(Element(ElementKey(RuntimeId([42, {number}]))))"
        )),
        window: 1,
        app: "NotRead".to_owned(),
        read: format!("FocusRead {{ fields: FocusReadFields {{ name: Ok({name}), {unread} }} }}"),
        placed: if focus { FOCUS_PLACED } else { ENTERED_PLACED }.to_owned(),
        composed: "Composed { plain: Behaviours(0), edit: None }".to_owned(),
        reported,
    }
}

/// What the focus's place read of a test's control: no shortcut, no level.
const FOCUS_PLACED: &str = "Focus { keyboard_shortcut: Ok(None), level: Ok(None) }";

/// What an entered ancestor's place read of a test's control: no list's
/// shortcut.
const ENTERED_PLACED: &str = "Entered { list_shortcut: Ok(None) }";

/// What a line entry's read holds of the facts its speech and
/// presentability add, none of which the tests' controls have.
const PRESENTATION: &str =
    "position_in_set: Ok(None), set_size: Ok(None), is_content: Ok(None), system_menu: Ok(None)";

/// What a fixture commit holds of its focus, which nothing was read of.
pub(super) fn fixture_entry() -> EntryFields {
    let unread = format!(
        "name: Ok(None), role: Ok(None), value: Ok(None), states: Ok(None), description: Ok(None), {PRESENTATION}"
    );
    EntryFields {
        identity: None,
        window: 1,
        app: "NotRead".to_owned(),
        read: format!("FocusRead {{ fields: FocusReadFields {{ {unread} }} }}"),
        placed: FOCUS_PLACED.to_owned(),
        composed: "Composed { plain: Behaviours(0), edit: None }".to_owned(),
        reported: NEVER_SAID.to_owned(),
    }
}

/// The record after a commit of the generation `generation`, the first's 2, since
/// the starting state is the first: of the line `names`, whose focus was
/// announced and accepted as a UI Automation focus, found as control `found`
/// or not.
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
    let line = names.iter().enumerate().map(|(at, number)| {
        let said = said.contains(number);
        entry(*number, said, at == 0 || said)
    });
    Held {
        generation: Some(format!("Generation<Focus>({generation})")),
        detached: false,
        node: found,
        line: line.collect(),
        late: Vec::new(),
        queued: accepted.map(|number| ids(&[number])[0]),
    }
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
        verbatim_protocol::peer::batch::Known::Runtime(RuntimeId(vec![42, runtime(*number)]))
    });
    format!("{:?}", known.collect::<Vec<_>>())
}

#[test]
fn a_first_focus_found_is_watched_cuts_and_enters_every_ancestor() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        held(&mut rig),
        Held {
            generation: None,
            detached: false,
            node: None,
            line: Vec::new(),
            late: Vec::new(),
            queued: None,
        }
    );
    let did = gains(&mut rig, 1, (&[2, 3], WalkEnd::Top), 1);
    assert_eq!(did, FOUND);
    assert_eq!(rig.until, Some(stops_at(&[])));
    assert_eq!(held(&mut rig), live(2, Some(1), &[1, 2, 3]));
    let outermost_first = [entered(3), entered(2), gained(1, true)];
    assert_eq!(reacted(&mut rig), outermost_first);
}

#[test]
fn a_focus_that_meets_the_line_joins_it_drops_the_old_watch_and_enters_only_what_it_walked() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let did = gains(&mut rig, 4, (&[5], WalkEnd::Met(1)), 4);
    assert_eq!(did, joined(&[1], "c4"));
    assert_eq!(rig.until, Some(stops_at(&[1, 2, 3])));
    // Met at place 1, control 2: the new line is 4, 5, then 2 and 3.
    assert_eq!(held(&mut rig), live(3, Some(4), &[4, 5, 2, 3]));
    assert_eq!(reacted(&mut rig), [entered(5), gained(4, true)]);
}

#[test]
fn a_focus_inside_the_committed_focus_enters_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let did = gains(&mut rig, 4, (&[], WalkEnd::Met(0)), 4);
    assert_eq!(did, joined(&[], "c4"));
    // The old focus, now an ancestor, keeps what was said of it.
    let kept = live_said(3, Some(4), &[4, 1, 2, 3], &[4, 1], Some(4));
    assert_eq!(held(&mut rig), kept);
    assert_eq!(reacted(&mut rig), [gained(4, true)]);
}

#[test]
fn a_focus_whose_node_is_not_found_is_committed_unfound() {
    let mut rig = Rig::listening_with(&[APP]);
    let did = gains(&mut rig, 1, (&[2], WalkEnd::Top), 1);
    assert_eq!(did, FOUND);
    assert_eq!(reacted(&mut rig), [entered(2), gained(1, true)]);
    // The application reports another element focused, as Start's search
    // results do.
    let did = gains(&mut rig, 4, (&[], WalkEnd::Top), 9);
    // Control 1 left the line, so its speech is dropped; the walk met
    // nothing, so the foreground steps run.
    let unfound = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "drop stale 1",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c4",
    ];
    assert_eq!(did, unfound);
    assert_eq!(held(&mut rig), live(3, None, &[4]));
    assert_eq!(reacted(&mut rig), [gained(4, false)]);
}

#[test]
fn a_first_focus_not_found_is_committed_unfound() {
    let mut rig = Rig::listening_with(&[APP]);
    let did = gains(&mut rig, 1, (&[2], WalkEnd::Top), 9);
    let unfound = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c1",
    ];
    assert_eq!(did, unfound);
    assert_eq!(held(&mut rig), live(2, None, &[1, 2]));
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
        &["gave up focus after waiting: GaveUp(Step(Failed(Call(TimedOut))))"] as &[&str],
    ]
    .into_iter();
    // A walk that failed after its element's read is the walk that read no
    // line, which commits (`a_walk_that_read_no_line_commits_by_its_failure`).
    let failures: [fn(&mut Rig) -> Did; 2] = [
        |rig| rig.answer(Peer::Listener, Outcome::NotThere),
        |rig| {
            let steps = vec![
                StepOutcome::Failed(TIMED_OUT),
                StepOutcome::Failed(TIMED_OUT),
            ];
            rig.answer(Peer::Listener, super::answered(steps))
        },
    ];
    for fails in failures {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        let mut before = held(&mut rig);
        assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
        fails(&mut rig).nothing();
        // The focus became the last queued focus as it joined, as NVDA's
        // `lastQueuedFocusObject` does, whatever its handling came to.
        before.queued = ids(&[4]).first().copied();
        assert_eq!(held(&mut rig), before);
        assert_eq!(reacted(&mut rig), []);
        // The ping that `kept` sends to learn what the listener keeps.
        assert_eq!(rig.kept(Peer::Listener), ids(&[4]));
        assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
        assert_eq!(rig.until, Some(stops_at(&[1, 2, 3])));
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

#[test]
fn a_focus_whose_find_ends_unanswered_leaves_the_record_as_it_was() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let mut before = held(&mut rig);
    assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
    assert_eq!(hears(&mut rig, 4, 1, &[], WalkEnd::Met(1)), ["ask 40 Read"]);
    rig.answer(APP, Outcome::NotResponding).nothing();
    before.queued = ids(&[4]).first().copied();
    assert_eq!(held(&mut rig), before);
    assert_eq!(reacted(&mut rig), []);
    assert_eq!(
        rig.decided(),
        ["gave up focus after waiting: GaveUp(Unanswered(NotResponding))"]
    );
}

/// A focus whose keyboard focus read had no answer is not known to lack
/// the focus: it is read as any other, whatever why.
#[test]
fn a_focus_whose_keyboard_focus_read_failed_is_read() {
    use verbatim_protocol::peer::{AppFailure, NoAnswer};
    let whys = [
        NoAnswer::Gone,
        NoAnswer::Failed(AppFailure::Unreadable),
        NoAnswer::Defect,
    ];
    for why in whys {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        let checked = Checked {
            worked: fixtures::worked(0, 0, 0),
            probe: None,
            keyboard_focus: Some(Err(why)),
            kept: std::iter::empty().collect(),
        };
        let tell = focus_tell(4, 1, Some(checked));
        assert_eq!(rig.heard(tell), ["ask Listener Read Ancestors"], "{why:?}");
    }
}

/// A focus whose name read failed is said as one with no name: Core
/// empties the failure, which the reader logged as it took it.
#[test]
fn a_focus_whose_name_read_failed_is_said_unnamed() {
    use verbatim_protocol::peer::AppFailure;
    let mut reported = Vec::new();
    for name in [Ok(None), Err(AppFailure::TimedOut)] {
        let mut rig = Rig::listening_with(&[APP]);
        let mut read = super::control(1, 1);
        for answer in &mut read.values.0 {
            if answer.id == PropertyId::Name {
                answer.value = name.clone();
            }
        }
        let ancestry = super::walk(vec![super::control(2, 1)], WalkEnd::Top);
        let steps = vec![
            StepOutcome::Done(Done::Read(read)),
            StepOutcome::Done(ancestry),
        ];
        let mut did = super::focuses(&mut rig, 1, 1);
        did.push(rig.answer(Peer::Listener, super::answered(steps)));
        did.push(super::finds(&mut rig, 1, 1));
        // With no name and no role, the focus says nothing.
        assert_eq!(did, super::FOUND[..5], "{name:?}");
        let held = held(&mut rig);
        reported.push(held.line[0].reported.clone());
    }
    let unnamed = "Reported { name: Was(None), value: Was(None), states: Was(StateSet(0)), description: Was(None) }";
    assert_eq!(reported, [unnamed; 2]);
}

/// It never has its focus, or is a repeat of the last queued focus: each
/// refusal is logged on the tell's own trace.
#[test]
fn a_focus_that_is_not_accepted_is_dropped_unread() {
    let unfocused = Checked {
        worked: fixtures::worked(0, 0, 0),
        probe: None,
        keyboard_focus: Some(Ok(false)),
        kept: std::iter::empty().collect(),
    };
    let repeated = Checked {
        worked: fixtures::worked(0, 0, 0),
        probe: None,
        keyboard_focus: None,
        kept: [(fixtures::sent(1, 1), Ok(true))].into_iter().collect(),
    };
    let refused = [
        (4, unfocused, "Refused(NoKeyboardFocus)"),
        (1, repeated, "Refused(Repeat)"),
    ];
    for (number, checked, logged) in refused {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        let before = held(&mut rig);
        let tell = focus_tell(number, 1, Some(checked));
        assert_eq!(rig.heard(tell), [""; 0], "{number}");
        assert_eq!(held(&mut rig), before);
        assert_eq!(reacted(&mut rig), []);
        assert_eq!(rig.decided(), [logged]);
    }
}

/// A tell whose cached caret value has the wrong kind broke the
/// listener's rule: the focus is dropped, a defect, not judged as if the
/// value were absent.
#[test]
fn a_focus_whose_cached_class_name_has_the_wrong_kind_is_dropped() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let before = held(&mut rig);
    let mut tell = super::focus_of(4, 1, None);
    let class = tell
        .cached
        .0
        .iter_mut()
        .find(|read| read.id == PropertyId::ClassName);
    class.expect("a focus's tell caches its class name").value =
        Ok(Some(verbatim_model::property::PropertyValue::Flag(true)));
    rig.defects.push(crate::Defect::Uncached);
    assert_eq!(rig.heard(ListenerTell::UiaFocus(tell)), [""; 0]);
    assert_eq!(held(&mut rig), before);
    assert_eq!(rig.decided(), [""; 0]);
}

/// Tab, then a quick Shift+Tab: the focus returns to the last focus accepted
/// while the newer one is still read. NVDA judges the repeat against the
/// last focus queued, the newer one (`UIAHandler/__init__.py` 902 to 917), so
/// it queues the return and says it; the focus job judges it at its turn,
/// when the newer one is accepted, and reads it.
#[test]
fn a_return_to_the_last_focus_accepted_behind_a_newer_focus_is_said() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
    let still = Checked {
        worked: fixtures::worked(0, 0, 0),
        probe: None,
        keyboard_focus: None,
        kept: [(fixtures::sent(1, 1), Ok(true))].into_iter().collect(),
    };
    let back = focus_tell(1, 1, Some(still));
    rig.heard(back).nothing();
    assert_eq!(hears(&mut rig, 4, 1, &[], WalkEnd::Met(1)), ["ask 40 Read"]);
    let next = [
        "ask 40 Follow",
        "drop stale 1",
        "say c4",
        "ask Listener Read Ancestors",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(finds(&mut rig, 4, 1), next);
    assert_eq!(hears(&mut rig, 1, 1, &[], WalkEnd::Met(1)), ["ask 40 Read"]);
    assert_eq!(finds(&mut rig, 1, 1), joined(&[2], "c1")[2..].to_vec());
    assert_eq!(held(&mut rig), live(4, Some(1), &[1, 2, 3]));
    assert_eq!(reacted(&mut rig), [gained(4, true), gained(1, true)]);
}

/// A question about a node of a reader whose pipe is closed is answered
/// as about a node not there, the same while its child has not exited and
/// once it has; a question about its program waits for the next run.
#[test]
fn a_question_about_a_node_of_a_closed_reader_is_not_there_before_and_after_its_exit() {
    let mut rig = Rig::listening_with(&[APP]);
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
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(6)))",
            "WatchEnded(RequestNumber(10), Unanswered(ReaderEnded))",
            "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn the_end_of_the_focuss_reader_detaches_it_and_keeps_its_line() {
    let mut rig = Rig::listening_with(&[APP]);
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
        ..live(2, None, &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), detached);
    // The focus's watch and the late call were the application's.
    assert_eq!(rig.woke(), [probe::Woke::Unanswered(ended())]);
    assert_eq!(
        rig.decided(),
        [
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(6)))",
            "WatchEnded(RequestNumber(10), Unanswered(ReaderEnded))",
            "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn after_a_detach_a_focus_in_the_same_window_meets_the_kept_ancestors() {
    let mut rig = Rig::listening_with(&[APP]);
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
            "ask 40 Follow",
            "drop stale 1",
            "say c4"
        ]
    );
    assert_eq!(held(&mut rig), live(3, Some(4), &[4, 2, 3]));
    assert_eq!(reacted(&mut rig), [gained(4, true)]);
    assert_eq!(
        rig.decided(),
        [
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(6)))",
            "WatchEnded(RequestNumber(10), Unanswered(ReaderEnded))",
            "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))"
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
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    rerun(&mut rig);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    assert_eq!(finds(&mut rig, 1, 1), ["ask 40 Follow"]);
    assert_eq!(held(&mut rig), live(3, Some(1), &[1, 2, 3]));
    assert_eq!(reacted(&mut rig), []);
    assert_eq!(rig.read(|core| core.focus().kept_ids()), [None, None]);
    assert_eq!(
        rig.decided(),
        [
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(6)))",
            "WatchEnded(RequestNumber(10), Unanswered(ReaderEnded))",
            "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))"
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
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let walked = hears(&mut rig, 1, 1, &[2, 3], WalkEnd::Top);
    assert_eq!(walked, ["ask 40 Read"]);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        [
            "close gone",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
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
    // The commit is told as any is.
    assert_eq!(
        reacted(&mut rig),
        [entered(3), entered(2), gained(1, false)]
    );
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    assert_eq!(finds(&mut rig, 1, 1), ["ask 40 Follow"]);
    assert_eq!(held(&mut rig), live(3, Some(1), &[1, 2, 3]));
    // Attached silently.
    assert_eq!(reacted(&mut rig), []);
    assert_eq!(
        rig.decided(),
        [
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(6)))",
            "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// Another element focused, or a read that fails, leaves the focus detached.
#[test]
fn a_detached_focus_another_element_replaced_stays_detached() {
    // What each pass logs, in order.
    let mut each_logged = [
        &[
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(6)))",
            "WatchEnded(RequestNumber(10), Unanswered(ReaderEnded))",
            "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))",
        ] as &[&str],
        &[
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(6)))",
            "WatchEnded(RequestNumber(10), Unanswered(ReaderEnded))",
            "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))",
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
        ..live(2, None, &[1, 2, 3])
    };
    for answered in [Some(4), None] {
        let mut rig = Rig::listening_with(&[APP]);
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
        identified(1, 5, PropertyReads::default())
    } else {
        control(1, 5)
    };
    read.window = of_other(read.window);
    read.node = NodeRef::Uia(UiaNodeRef::sent(
        Id::mint(Keeper::Root, number),
        Some(read.window.clone()),
    ));
    read
}

/// The listener tells of a UI Automation focus on [`other_control`], by
/// the token 7, while the reattach job waits at the front: the focus job
/// runs once the reattach job's question is withdrawn at the handling
/// deadline, and the listener and the other application answer its reads,
/// with no ancestors.
fn focuses_the_other(rig: &mut Rig) -> Did {
    let mut tell = fixtures::focus(7);
    let window = of_other(fixtures::window(5));
    tell.element = Told::Element {
        token: TokenRef::sent(Id::mint(Keeper::Root, 7), Some(window)),
        runtime_id: fixtures::element_key(&[42, 1]),
    };
    tell.process = ProcessKey::Run(OTHER.run());
    tell.window = fixtures::window_of_class(5, "RAIL_WINDOW");
    let facts = &mut tell.window;
    for facet in [&mut facts.window, &mut facts.root, &mut facts.root_owner] {
        facet.process = verbatim_model::window::ServingProcess::Process(OTHER.run().pid);
    }
    rig.heard(ListenerTell::UiaFocus(tell)).nothing();
    let mut did = rig.pass(verbatim_model::HANDLING_DEADLINE);
    let ancestry = super::walk(Vec::new(), WalkEnd::Top);
    let steps = vec![
        StepOutcome::Done(Done::Read(other_control(7, false))),
        StepOutcome::Done(ancestry),
    ];
    let read = super::answered(steps);
    did.push(rig.answer(Peer::Listener, read));
    let steps = vec![StepOutcome::Done(Done::Read(other_control(101, true)))];
    did.push(rig.answer(OTHER, super::answered(steps)));
    did
}

/// A focus told while the reattach job waits commits only once the job's
/// question is withdrawn, which ends the job: the outpost's late answer,
/// though it reads the element the focus holds once it is detached again,
/// changes nothing. The job holds the front from its read of the focus to
/// its answer, so no commit comes between them.
#[test]
fn a_reattach_answered_after_another_commit_changes_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.up(OTHER);
    first(&mut rig);
    rerun(&mut rig);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    let committed = [
        "ask Listener Read Ancestors",
        "cancel 40 Withdrawn",
        "ask 50 Read",
        "ask 50 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c1",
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
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(6)))",
            "WatchEnded(RequestNumber(12), Unanswered(ReaderEnded))",
            "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))",
            "Ended(Outpost(ProcessRun { pid: Pid(50), created: 1 }), PeerGeneration(RequestNumber(8)))",
            "WatchEnded(RequestNumber(28), Unanswered(ReaderEnded))",
            "Exited(PeerGeneration(RequestNumber(8)), Deliberate(PipeClosed))",
            "Late(RequestNumber(16))"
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
        &["Ended(Listener, PeerGeneration(RequestNumber(2)))", "Exited(PeerGeneration(RequestNumber(2)), Deliberate(PipeClosed))"] as &[&str],
        &["Ended(Outpost(ProcessRun { pid: Pid(50), created: 1 }), PeerGeneration(RequestNumber(8)))", "Exited(PeerGeneration(RequestNumber(8)), Deliberate(PipeClosed))"] as &[&str],
    ]
    .into_iter();
    let mut each_ended = [&[], &["50 Deliberate(PipeClosed)"] as &[&str]].into_iter();
    // The reader that ends, and how it is run again.
    let readers: [(Peer, &[&str]); 2] = [
        (Peer::Listener, &["launch Listener"]),
        (OTHER.peer(), &["open 50", "launch Outpost"]),
    ];
    for (ends, serves) in readers {
        let mut rig = Rig::listening_with(&[APP]);
        rig.up(OTHER);
        first(&mut rig);
        let mut before = held(&mut rig);
        assert_eq!(
            rig.step(Input::PipeEnded(rig.generation(ends))),
            ["close gone"],
            "{ends:?}"
        );
        let passed = rig.pass(std::time::Duration::ZERO);
        assert_eq!(passed, serves, "{ends:?}");
        // The listener's end empties the last queued focus of its element,
        // so no record names an ended generation's id.
        if ends == Peer::Listener {
            before.queued = None;
        }
        assert_eq!(held(&mut rig), before, "{ends:?}");
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
        assert_eq!(rig.ended(), each_ended.next().expect("a pass"));
    }
}

#[test]
fn the_end_of_the_readers_run_leaves_an_unfound_focus_as_it_was() {
    let mut rig = Rig::listening_with(&[APP]);
    let did = gains(&mut rig, 1, (&[2], WalkEnd::Top), 9);
    assert_eq!(
        did,
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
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
        [
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(6)))",
            "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// Has the probe call the focus, and keep the call for it.
fn keeps_a_call(rig: &mut Rig) {
    assert_eq!(
        rig.does(|cx| {
            let focus = cx.read(|core| core.focus().node()).expect("a focus");
            let mut asked = focus.plan();
            asked
                .about_action(|subject| step::Activate { subject })
                .expect("the focus has an action");
            cx.call_focus(asked, probe::answered)
                .keep_for(FocusSlot::Probe);
        }),
        ["ask 40 Activate"]
    );
}

fn ended() -> verbatim_protocol::peer::NotRead {
    verbatim_protocol::peer::NotRead::Unanswered(verbatim_protocol::peer::Unanswered::ReaderEnded)
}

#[test]
fn a_late_result_for_the_focus_is_kept_until_another_object_is_committed() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    keeps_a_call(&mut rig);
    let kept = Held {
        late: vec![FocusSlot::Probe],
        ..live(2, Some(1), &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), kept);
    // The same object again keeps it.
    let did = gains(&mut rig, 1, (&[], WalkEnd::Met(1)), 1);
    assert_eq!(did, joined(&[], "c1"));
    let again = Held {
        late: vec![FocusSlot::Probe],
        ..live(3, Some(1), &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), again);
    let did = gains(&mut rig, 4, (&[], WalkEnd::Met(1)), 4);
    let dropped = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "drop stale 1 2",
        "say c4",
        "cancel 40 Withdrawn Withdrawn",
    ];
    assert_eq!(did, dropped);
    assert_eq!(held(&mut rig), live(4, Some(4), &[4, 2, 3]));
    assert_eq!(rig.woke(), []);
}

#[test]
fn a_late_result_for_an_older_commit_is_dropped_and_logged() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(
        rig.does(|cx| {
            let older = cx.read(|core| core.focus().node()).expect("a focus");
            cx.change(|core| core.commit_focus_fixture(None, fixtures::window(1)));
            let mut asked = older.plan();
            asked
                .about_action(|subject| step::Activate { subject })
                .expect("the focus has an action");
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
        queued: ids(&[1]).first().copied(),
        ..live(3, None, &[])
    };
    assert_eq!(held(&mut rig), fixture);
}

/// The detach is the peers' job, behind the job that asked, so the handle is
/// carried out of it, as no feature may.
#[test]
fn a_late_result_for_a_detached_focus_is_dropped_and_logged() {
    let mut rig = Rig::listening_with(&[APP]);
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
        ..live(2, None, &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), detached);
    // The question waits for the reader.
    rig.does(move |cx| {
        let mut asked = focus.plan();
        asked
            .about_action(|subject| step::Activate { subject })
            .expect("the focus has an action");
        cx.call_focus(asked, probe::answered)
            .keep_for(FocusSlot::Probe);
    })
    .nothing();
    assert_eq!(
        rig.decided(),
        [
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(6)))",
            "WatchEnded(RequestNumber(10), Unanswered(ReaderEnded))",
            "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))",
            "NotFocused(Late(Probe))"
        ]
    );
    assert_eq!(held(&mut rig), detached);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn an_item_of_the_focuss_watch_is_its_features_job() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let watch = rig.last(APP);
    let changed = fixtures::changed(PropertyId::Value, Ok(None));
    rig.followed(APP, watch, fixtures::followed(changed.clone(), 7))
        .nothing();
    let watched = rig.read(|core| {
        let watched = core.features.probe.watched().iter();
        let watched = watched.map(|item| (item.at(), item.kind(), item.said().clone()));
        watched.collect::<Vec<_>>()
    });
    let item = (
        verbatim_protocol::peer::Time(0),
        EventKind::UiaPropertyChanged,
        crate::machinery::event::Said::Uia(changed),
    );
    assert_eq!(watched, [item]);
}

/// A fixture commit leaves the last focus accepted empty, so the walk stops
/// nowhere, and a return to the committed focus's window cuts and enters it.
#[test]
fn after_a_fixture_commit_the_walk_is_given_no_stops() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1)))
        .nothing();
    let fixture = Held {
        node: None,
        line: vec![fixture_entry()],
        ..live(2, None, &[])
    };
    assert_eq!(held(&mut rig), fixture);
    let did = gains(&mut rig, 1, (&[2], WalkEnd::Top), 1);
    assert_eq!(did, FOUND);
    assert_eq!(rig.until, Some(stops_at(&[])));
    assert_eq!(held(&mut rig), live(3, Some(1), &[1, 2]));
    assert_eq!(reacted(&mut rig), [entered(2), gained(1, true)]);
}

/// So a fixture's handle is refused once a real commit follows it.
#[test]
fn each_commit_is_numbered_one_more_than_the_last() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1)))
        .nothing();
    first(&mut rig);
    assert_eq!(held(&mut rig), live(3, Some(1), &[1, 2, 3]));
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
        ..live(3, None, &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), detached);
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1)))
        .nothing();
    let fixture = Held {
        node: None,
        line: vec![fixture_entry()],
        queued: ids(&[1]).first().copied(),
        ..live(4, None, &[])
    };
    assert_eq!(held(&mut rig), fixture);
    assert_eq!(
        rig.decided(),
        [
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(6)))",
            "WatchEnded(RequestNumber(10), Unanswered(ReaderEnded))",
            "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The listener keeps the last focus accepted's element, and nothing it read
/// for the job.
#[test]
fn the_listener_keeps_the_last_focus_accepteds_element_alone() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(rig.kept(Peer::Listener), ids(&[1]));
    assert_eq!(
        gains(&mut rig, 4, (&[], WalkEnd::Met(1)), 4),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "drop stale 1",
            "say c4",
            "cancel 40 Withdrawn"
        ]
    );
    assert_eq!(rig.kept(Peer::Listener), ids(&[4]));
}

/// Its node is the program's focus only when both have an identity and they
/// are the same object.
#[test]
fn a_focus_has_a_node_only_if_the_focused_element_is_its_own() {
    let unnamed = |number| fixtures::node_read(number, 1, PropertyReads::default());
    let found = |number| identified(number, 1, PropertyReads::default());
    let cases = [
        (true, Some(found(1)), true),
        (true, Some(found(2)), false),
        (true, Some(unnamed(1)), false),
        (false, Some(found(1)), false),
        (false, Some(unnamed(1)), false),
    ];
    for (identified_read, focused, has_node) in cases {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
        let mut element = control(1, 1);
        if !identified_read {
            let id = PropertyId::RuntimeId;
            let each = element.values.0.iter_mut().filter(|answer| answer.id == id);
            each.for_each(|answer| answer.value = Ok(None));
        }
        let steps = vec![
            StepOutcome::Done(Done::Read(element)),
            StepOutcome::Done(super::walk(Vec::new(), WalkEnd::Top)),
        ];
        assert_eq!(
            rig.answer(Peer::Listener, super::answered(steps)),
            ["ask 40 Read"]
        );
        let mut read = focused.expect("a read");
        read.node = fixtures::node(101, 1);
        let steps = vec![StepOutcome::Done(Done::Read(read))];
        let label = format!("{identified_read} {has_node}");
        // A focus with a node is watched.
        let watched = has_node.then_some("ask 40 Follow");
        let cut = ["work FocusWindow(Foreground)", "stop all speech", "say c1"];
        let did: Vec<_> = watched.into_iter().chain(cut).collect();
        let found = rig.answer(APP, super::answered(steps));
        assert_eq!(found, did, "{label}");
        let found = has_node.then_some(1);
        let mut expected = live(2, found, &[1]);
        if !identified_read {
            expected.line[0].identity = None;
        }
        assert_eq!(held(&mut rig), expected, "{label}");
    }
}

/// What a job judges of the focus it kept: whether it is the focus, and
/// whether it is still of the commit it was kept from.
fn judged(rig: &mut Rig, kept: &crate::FocusHandle) -> (bool, bool) {
    let kept = kept.clone();
    let judged = rig.doing(move |cx| (cx.is(&kept), cx.still(&kept)));
    rig.done().nothing();
    judged
}

/// The focus the record lends now.
fn kept(rig: &mut Rig) -> crate::FocusHandle {
    rig.read(|core| core.focus().focus_handle())
        .expect("a focus is committed")
}

/// `is` is NVDA's `obj == api.getFocusObject()` (`eventHandler.py` 229 to
/// 232): the same control committed again is the focus, though not still of
/// its commit, and another control is neither.
#[test]
fn a_kept_focus_is_the_focus_while_its_control_is_and_still_only_in_its_commit() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let one = kept(&mut rig);
    assert_eq!(judged(&mut rig, &one), (true, true));
    let did = gains(&mut rig, 1, (&[], WalkEnd::Met(1)), 1);
    assert_eq!(did, joined(&[], "c1"));
    assert_eq!(judged(&mut rig, &one), (true, false));
    let again = kept(&mut rig);
    assert_eq!(judged(&mut rig, &again), (true, true));
    assert_eq!(
        gains(&mut rig, 4, (&[], WalkEnd::Met(1)), 4),
        joined(&[1, 2], "c4")
    );
    assert_eq!(judged(&mut rig, &one), (false, false));
    assert_eq!(judged(&mut rig, &again), (false, false));
    // The focus comes back to control 1: NVDA's `==` holds again.
    assert_eq!(
        gains(&mut rig, 1, (&[], WalkEnd::Met(1)), 1),
        joined(&[3], "c1")
    );
    assert_eq!(judged(&mut rig, &one), (true, false));
}

/// A kept focus with no identity is nothing another can be told from, so
/// it is the focus only while still of its commit.
#[test]
fn a_kept_focus_with_no_identity_is_the_focus_only_while_still() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1)))
        .nothing();
    let unidentified = kept(&mut rig);
    assert_eq!(judged(&mut rig, &unidentified), (true, true));
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1)))
        .nothing();
    assert_eq!(judged(&mut rig, &unidentified), (false, false));
}

/// A detach writes no new commit, so what was kept of it is still of it;
/// attaching it again at the new outpost is a commit.
#[test]
fn a_detach_keeps_the_generation_and_a_reattach_bumps_it() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let one = kept(&mut rig);
    rerun(&mut rig);
    assert!(rig.read(|core| core.focus().detached()));
    assert_eq!(judged(&mut rig, &one), (true, true));
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    assert_eq!(finds(&mut rig, 1, 1), ["ask 40 Follow"]);
    assert!(!rig.read(|core| core.focus().detached()));
    assert_eq!(judged(&mut rig, &one), (true, false));
    let ended = [
        "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(6)))",
        "WatchEnded(RequestNumber(10), Unanswered(ReaderEnded))",
        "Exited(PeerGeneration(RequestNumber(6)), Deliberate(PipeClosed))",
    ];
    assert_eq!(rig.decided(), ended);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The listener reads the focus on control 4, and its ancestors step fails
/// with `failed`: the walk read no line.
#[track_caller]
pub(super) fn reads_no_line(rig: &mut Rig, failed: StepOutcome) -> Did {
    let steps = vec![StepOutcome::Done(Done::Read(control(4, 1))), failed];
    rig.answer(Peer::Listener, super::answered(steps))
}

/// A walk that read no line is resolved by its failure
/// (`docs/design/live-focus.md`, section 6.4, step 1): the parent read with
/// nothing found commits the focus with no ancestors, as NVDA's chain goes
/// on to the desktop; a due passed ends the job with nothing committed; a
/// broken rule ends it logged.
#[test]
fn a_walk_that_read_no_line_commits_by_its_failure() {
    use verbatim_protocol::peer::Failure;
    use verbatim_protocol::peer::batch::Missing;
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
    let gone = StepOutcome::NotThere(Missing::Object);
    assert_eq!(reads_no_line(&mut rig, gone), ["ask 40 Read"]);
    // Met nothing: the old focus's speech is dropped, the foreground steps
    // run while the old watch is withdrawn, and the line is the focus alone.
    let cut = [
        "ask 40 Follow",
        "drop stale 1",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c4",
    ];
    assert_eq!(finds(&mut rig, 4, 1), cut);
    let line = held(&mut rig).line;
    assert_eq!(line.len(), 1);
    assert_eq!(reacted(&mut rig), [gained(4, true)]);
    // The approved loss logs nothing; the broken rule is the job's failure.
    let gave_up: &[&str] = &["gave up focus after waiting: GaveUp(Step(Failed(Defect)))"];
    for (failure, logged) in [
        (Failure::PastDue, &[] as &[&str]),
        (Failure::Defect, gave_up),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        let before = held(&mut rig);
        assert_eq!(focuses(&mut rig, 4, 1), ["ask Listener Read Ancestors"]);
        reads_no_line(&mut rig, StepOutcome::Failed(failure)).nothing();
        assert_eq!(reacted(&mut rig), []);
        assert_eq!(held(&mut rig).line, before.line);
        assert_eq!(rig.decided(), logged);
    }
}

/// What the listener's check found of a focus: the element of `kept`
/// still focused or not, and the keyboard focus `keyboard_focus`.
fn checked_with(
    kept: Vec<(u64, Result<bool, NoAnswer>)>,
    keyboard_focus: Option<Result<bool, NoAnswer>>,
) -> Checked {
    Checked {
        worked: fixtures::worked(0, 0, 0),
        probe: None,
        keyboard_focus,
        kept: kept
            .into_iter()
            .map(|(number, kept)| (fixtures::sent(number, 1), kept))
            .collect(),
    }
}

/// The tell's window, with another top-level window in front and active.
fn behind(mut tell: UiaFocusTell) -> ListenerTell {
    use verbatim_model::objects::WindowRelation;
    let facts = &mut tell.window;
    if let Some(front) = facts.foreground.as_mut() {
        front.window_is = WindowRelation::Outside;
        front.root_owner_is = WindowRelation::Outside;
        front.same_root_owner = false;
    }
    if let Some(active) = facts.active.as_mut() {
        active.window_is = WindowRelation::Outside;
    }
    ListenerTell::UiaFocus(tell)
}

/// The UI Automation arrival chain's checks run in NVDA's order, each tell
/// refused by the first that refuses it (`UIAHandler/__init__.py` 887 to
/// 922, then `eventHandler.shouldAcceptEvent`): not native, then the
/// repeat, then acceptance, then the keyboard focus. Each refusal is logged
/// on the tell's own trace, makes no entry and leaves the last queued focus
/// as it was.
#[test]
fn the_arrival_chains_checks_run_in_order() {
    let repeated = || checked_with(vec![(1, Ok(true))], None);
    let unfocused = || checked_with(Vec::new(), Some(Ok(false)));
    let foreign = |mut tell: UiaFocusTell| {
        tell.window = fixtures::window_of_class(1, "Edit");
        ListenerTell::UiaFocus(tell)
    };
    let focus_of = super::focus_of;
    let cases: [(ListenerTell, &str); 3] = [
        (
            foreign(focus_of(1, 1, Some(repeated()))),
            "Refused(NotNative)",
        ),
        (behind(focus_of(1, 1, Some(repeated()))), "Refused(Repeat)"),
        (
            behind(focus_of(4, 1, Some(unfocused()))),
            "Refused(Acceptance(Unrelated))",
        ),
    ];
    for (tell, logged) in cases {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        let before = held(&mut rig);
        rig.heard(tell).nothing();
        assert_eq!(held(&mut rig), before, "{logged}");
        assert_eq!(rig.decided(), [logged]);
    }
}

/// A repeat check with no answer drops nothing, as NVDA's `COMError` drops
/// nothing (`UIAHandler/__init__.py` 902 to 922): the focus is read.
#[test]
fn a_repeat_check_with_no_answer_drops_nothing() {
    use verbatim_protocol::peer::AppFailure;
    for kept in [
        Err(NoAnswer::Gone),
        Err(NoAnswer::Failed(AppFailure::TimedOut)),
        Err(NoAnswer::Defect),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        let name = format!("{kept:?}");
        let tell = focus_tell(1, 1, Some(checked_with(vec![(1, kept)], None)));
        assert_eq!(rig.heard(tell), ["ask Listener Read Ancestors"], "{name}");
    }
}

/// A text step about a node whose API reads no text, and an act on a node
/// with no action, are refused as a reader refuses them, never written: an
/// MSAA object has no text and a plain window neither text nor action.
#[test]
fn a_step_about_a_text_or_action_its_node_lacks_is_refused_unwritten() {
    use crate::machinery::focus::{action_subject, text_subject};
    let element = fixtures::node(1, 1);
    let object = fixtures::msaa_node(2, 1);
    let window = verbatim_protocol::peer::NodeRef::Window(fixtures::sent(3, 1));
    assert!(text_subject(&element).is_ok());
    let refused = |node| format!("{:?}", text_subject(node));
    assert_eq!(refused(&object), "Err(Refused(NoText))");
    assert_eq!(refused(&window), "Err(Refused(Unsupported))");
    let acts = [&element, &object, &window].map(|node| action_subject(node).is_ok());
    assert_eq!(acts, [true, true, false]);
    assert_eq!(
        format!("{:?}", action_subject(&window)),
        "Err(Refused(Unsupported))"
    );
}
