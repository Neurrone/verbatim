//! What each way of reading a focus does when its read fails part way, when
//! the ancestry held is replaced or its reader ends while the read is out: the
//! event's element read by the listener, and a drawn object read by its outpost.
//! The watch items that move the focus are in `pump.rs`.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::batch::{Done, Missing, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{Failure, NodeWindow, fixtures};

use super::{Held, held, live, stops_at};
use crate::tests::APP;
use crate::tests::inputs::{
    TIMED_OUT, answered, as_found, committed_read, control, control_of, finds, first, focuses, has,
    hears, identified, joined, walk, windowed,
};
use crate::tests::msaa::{MSAA_READ, client, drawn, msaa_focus, object};
use crate::tests::rig::{Did, Rig};
use crate::{Input, Peer};

/// Control 4 committed over the focus committed ahead of it, whose watch went as
/// it was committed.
const OVER_AHEAD: [&str; 5] = [
    "ask 40 Follow",
    "drop stale 1",
    "work FocusWindow(Foreground)",
    "stop all speech",
    "say c4",
];

const EVENT_READ: &str = "ask Listener Read Ancestors";

/// The MSAA object that a drawn focus is on, node 21.
const DRAWN: verbatim_model::objects::MsaaIds = client(3);

/// The listener tells of an MSAA focus, whose object is drawn and read with its
/// ancestors.
#[track_caller]
fn draws(rig: &mut Rig) {
    assert_eq!(msaa_focus(rig, DRAWN, "Edit"), ["ask 40 Read"]);
    drawn(rig, 21, DRAWN);
}

/// The application answers the drawn focus's read, its ancestors' with `above`.
#[track_caller]
fn drawn_read(rig: &mut Rig, above: StepOutcome) -> Did {
    let read = committed_read(object(21, DRAWN, true));
    rig.answer(APP, answered([StepOutcome::Done(read), above]))
}

/// A walk that took no ancestor and ended at `end`.
fn ended_at(end: ReaderCrossingWalkEnd) -> StepOutcome {
    StepOutcome::Done(walk(Vec::new(), end))
}

/// Another focus is committed ahead of the queue while the focus job waits, as
/// the sleeping focus will be when the secure desktop comes up (ADR 0003, "The
/// secure desktop and the lock state"). No entry of the queue commits one then,
/// so Core reports the `carried` facts that the job read before it.
fn commits_ahead(rig: &mut Rig, carried: usize) {
    rig.carried = carried;
    rig.reducer
        .change_ahead(|core| core.commit_focus_fixture(None, fixtures::window(1)));
}

#[test]
fn an_events_focus_is_read_again_when_another_is_committed_during_its_read() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(focuses(&mut rig, 4, 1), [EVENT_READ]);
    commits_ahead(&mut rig, 1);
    let met = ReaderCrossingWalkEnd::Before(1);
    let did = ["ask 40 Read", "cancel 40 Withdrawn"];
    assert_eq!(hears(&mut rig, 4, 1, &[], met), did);
    // Its place is one of the ancestry replaced.
    assert_eq!(finds(&mut rig, 4, 1), [EVENT_READ]);
    assert_eq!(rig.decided(), ["not focused Walk"]);
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(hears(&mut rig, 4, 1, &[5], end), ["ask 40 Read"]);
    assert_eq!(finds(&mut rig, 4, 1), OVER_AHEAD);
    assert_eq!(held(&mut rig), live(4, Some(4), &[4, 5]));
}

#[test]
fn a_drawn_focus_is_read_again_when_another_is_committed_during_its_read() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    draws(&mut rig);
    commits_ahead(&mut rig, 1);
    let met = ended_at(ReaderCrossingWalkEnd::Before(1));
    let did = [MSAA_READ, "cancel 40 Withdrawn"];
    assert_eq!(drawn_read(&mut rig, met), did);
    assert_eq!(rig.decided(), ["not focused Walk"]);
    let top = ended_at(ReaderCrossingWalkEnd::Exhausted);
    assert_eq!(
        drawn_read(&mut rig, top),
        [&OVER_AHEAD[1..4], &["say c21"]].concat()
    );
    assert_eq!(held(&mut rig).ancestry.len(), 1);
}

/// The same, committed as the listener's part is read and the focus's node is
/// looked for.
#[test]
fn a_node_search_a_commit_overtook_has_the_focus_read_again() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(focuses(&mut rig, 4, 1), [EVENT_READ]);
    let inside = ReaderCrossingWalkEnd::Before(0);
    assert_eq!(hears(&mut rig, 4, 1, &[], inside), ["ask 40 Read"]);
    commits_ahead(&mut rig, 3);
    let again = [EVENT_READ, "cancel 40 Withdrawn"];
    assert_eq!(finds(&mut rig, 4, 1), again);
    assert_eq!(rig.decided(), ["not focused Walk"]);
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(hears(&mut rig, 4, 1, &[], end), ["ask 40 Read"]);
    assert_eq!(finds(&mut rig, 4, 1), OVER_AHEAD);
    assert_eq!(held(&mut rig), live(4, Some(4), &[4]));
}

/// What Core logs of the end of the committed focus's outpost.
const ENDED: [&str; 3] = [
    "ended 40.1",
    "watch by request 2 of 40.1 ended Unanswered(ReaderEnded)",
    "exited 40.1 Deliberate(PipeClosed)",
];

/// The committed focus's outpost ends.
#[track_caller]
fn reader_ends(rig: &mut Rig) {
    let did = rig.step(Input::PipeEnded(rig.generation(APP)));
    assert_eq!(did, ["close gone"]);
}

/// Its program's new outpost is launched.
#[track_caller]
fn launches(rig: &mut Rig) {
    let did = rig.pass(std::time::Duration::ZERO);
    assert_eq!(did, ["open 40", "launch Outpost"]);
}

/// The ancestors the ended reader read are met by their identities, and the
/// focus is committed detached, as its node's reader ended, until the new
/// outpost reports it.
#[test]
fn an_events_focus_meets_the_ancestry_whose_reader_ended_during_its_read() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(focuses(&mut rig, 4, 1), [EVENT_READ]);
    reader_ends(&mut rig);
    let met = ReaderCrossingWalkEnd::Before(1);
    let said = ["drop stale 1", "say c4"];
    assert_eq!(hears(&mut rig, 4, 1, &[], met), said);
    launches(&mut rig);
    let detached = Held {
        detached: true,
        node: None,
        ..live(3, None, &[4, 2, 3])
    };
    assert_eq!(held(&mut rig), detached);
    assert_eq!(rig.decided(), ENDED);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// A drawn focus's node went with its reader, so nothing is left to read
/// (`docs/parity/focus-events.md`, "A focus whose outpost ended before its
/// turn"): the ancestry held stays.
#[test]
fn a_drawn_focus_whose_reader_ends_during_its_read_commits_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    draws(&mut rig);
    reader_ends(&mut rig);
    launches(&mut rig);
    let detached = held(&mut rig);
    assert!(detached.detached);
    assert_eq!(detached.ancestry, live(2, None, &[1, 2, 3]).ancestry);
    let gave_up = "gave up focus after waiting: GaveUp(Unanswered(ReaderEnded))";
    let [ended, watch, exited] = ENDED;
    assert_eq!(rig.decided(), [ended, watch, gave_up, exited]);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn a_drawn_focus_meets_an_ancestry_whose_reader_ended() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    rig.outpost_ends(APP).nothing();
    assert_eq!(rig.outpost_runs_again(APP), ["ask 40 Read"]);
    crate::tests::inputs::refinds(&mut rig, 9, 1).nothing();
    draws(&mut rig);
    assert_eq!(rig.until, Some(stops_at(&[1, 2, 3])));
    let met = ended_at(ReaderCrossingWalkEnd::Before(1));
    assert_eq!(drawn_read(&mut rig, met), ["drop stale 1", "say c21"]);
    let ancestry = held(&mut rig).ancestry;
    assert_eq!(ancestry[1..], live(3, None, &[4, 2, 3]).ancestry[1..]);
}

/// As the event's (`refused.rs`): said alone, however its walk failed.
#[test]
fn a_drawn_focus_whose_walk_fails_is_said_without_its_ancestors() {
    for failed in [
        StepOutcome::NotThere(Missing::Object),
        StepOutcome::Failed(Failure::Defect),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        draws(&mut rig);
        let said = [
            "drop stale 1",
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c21",
        ];
        assert_eq!(drawn_read(&mut rig, failed), said);
        assert_eq!(held(&mut rig).ancestry.len(), 1);
        assert_eq!(rig.decided(), [""; 0]);
    }
}

/// A walk that failed went nowhere near the desktop: a focus in a window inside the one
/// that holds the old focus is no change of window, so only the speech gone stale is
/// dropped and the foreground is not read again.
#[test]
fn a_failed_walk_inside_the_window_held_is_no_change_of_window() {
    let failed = || StepOutcome::NotThere(Missing::Object);
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(focuses(&mut rig, 4, 1), [EVENT_READ]);
    let read = windowed(control(4, 1), |window| {
        window.handle = WindowHandle::of::<5>();
    });
    let heard = [StepOutcome::Done(Done::Read(read)), failed()];
    assert_eq!(rig.answer(Peer::Listener, answered(heard)), ["ask 40 Read"]);
    let said = [
        "ask 40 Follow",
        "drop stale 1",
        "say c4",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(finds(&mut rig, 4, 1), said);

    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    draws(&mut rig);
    let read = windowed(object(21, DRAWN, true), |window| {
        window.top_level = WindowHandle::of::<1>();
    });
    let read = StepOutcome::Done(committed_read(read));
    let said = ["drop stale 1", "say c21", "cancel 40 Withdrawn"];
    assert_eq!(rig.answer(APP, answered([read, failed()])), said);
}

/// The rest of a walk that the listener stopped at the window above a gone element
/// is asked of the element's program in the one request that finds its focus, so the
/// window held is met: its title is said once, not with that focus or the next beside
/// it. A walk that ended at the program's edge has no rest to ask for.
#[test]
fn a_gone_elements_walk_goes_on_through_the_window_above() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), [EVENT_READ]);
    let window = [
        has(PropertyId::Role, PropertyValue::Role(Role::Window)),
        has(PropertyId::IsContent, PropertyValue::Flag(true)),
    ];
    let titled = identified(2, 1, control_of(2, window));
    let steps = [
        Done::Read(control(1, 1)),
        walk(vec![titled], ReaderCrossingWalkEnd::Exhausted),
    ];
    let did = rig.answer(Peer::Listener, answered(steps.map(StepOutcome::Done)));
    assert_eq!(did, ["ask 40 Read"]);
    let said = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c2 Window",
        "say c1",
    ];
    assert_eq!(finds(&mut rig, 1, 1), said);

    assert_eq!(focuses(&mut rig, 4, 3), [EVENT_READ]);
    let stopped = ReaderCrossingWalkEnd::Uia(WindowHandle::of::<1>());
    let rest = ["ask 40 Read Ancestors"];
    assert_eq!(hears(&mut rig, 4, 3, &[], stopped), rest);
    let mut focus = as_found(control(4, 3));
    focus.node = fixtures::node(104, 3);
    let steps = [
        Done::Read(focus),
        walk(Vec::new(), ReaderCrossingWalkEnd::Before(1)),
    ];
    let did = rig.answer(APP, answered(steps.map(StepOutcome::Done)));
    let said = [
        "ask 40 Follow",
        "drop stale 2",
        "say c4",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, said);

    let mut did = focuses(&mut rig, 5, 3);
    let met = ReaderCrossingWalkEnd::Before(1);
    did.push(hears(&mut rig, 5, 3, &[], met));
    did.push(finds(&mut rig, 5, 3));
    assert_eq!(did, joined(&[2, 3], "c5"));

    assert_eq!(focuses(&mut rig, 6, 3), [EVENT_READ]);
    let edge = ReaderCrossingWalkEnd::ProcessBoundary;
    assert_eq!(hears(&mut rig, 6, 3, &[], edge), ["ask 40 Read"]);
}

/// The listener's part of a walk stands however the rest of it, on from a window it
/// does not read, failed: the focus was read whole, so it is said, and with it the
/// ancestor the listener took. Its control is in a window inside the committed focus's
/// top-level one, so the speech before it is not stopped as for another window. No
/// failure of the rest is logged by Core.
#[test]
fn a_walk_whose_rest_fails_commits_the_listeners_part() {
    let fails = || {
        [
            StepOutcome::NotThere(Missing::Object),
            StepOutcome::Failed(TIMED_OUT),
            StepOutcome::Failed(Failure::Defect),
        ]
    };
    let stopped_at = WindowHandle::of::<1>();
    let inside = |number| {
        let inside = |window: &mut NodeWindow| window.handle = WindowHandle::of::<5>();
        windowed(control(number, 1), inside)
    };
    let ends = [
        ReaderCrossingWalkEnd::Msaa(stopped_at),
        ReaderCrossingWalkEnd::Uia(stopped_at),
    ];
    let each = ends
        .into_iter()
        .flat_map(|end| fails().map(|failed| (end, failed)));
    for (end, failed) in each {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        assert_eq!(focuses(&mut rig, 4, 1), [EVENT_READ]);
        let heard = [Done::Read(inside(4)), walk(vec![inside(6)], end)];
        let did = rig.answer(Peer::Listener, answered(heard.map(StepOutcome::Done)));
        assert_eq!(did, [MSAA_READ]);
        let mut focus = as_found(inside(4));
        focus.node = fixtures::node(104, 1);
        let read = StepOutcome::Done(Done::Read(focus));
        let did = rig.answer(APP, answered([read, failed]));
        let said = [
            "ask 40 Follow",
            "drop stale 1",
            "say c4",
            "cancel 40 Withdrawn",
        ];
        assert_eq!(did, said, "{end:?}");
        let mut expected = live(3, Some(4), &[4, 6]);
        for entry in &mut expected.ancestry {
            entry.window = 5;
        }
        assert_eq!(held(&mut rig), expected);
    }
}
