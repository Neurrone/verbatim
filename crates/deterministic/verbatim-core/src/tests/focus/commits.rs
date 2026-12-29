//! What each way of reading a focus does when its read fails part way, when
//! the ancestry held is replaced or its reader ends while the read is out: the
//! event's element read by the listener, and a drawn object read by its outpost.
//! The watch items that move the focus are in `pump.rs`.

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::batch::{Done, Missing, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{Failure, fixtures};

use super::{Held, held, live, stops_at};
use crate::Input;
use crate::tests::APP;
use crate::tests::inputs::{
    answered, as_found, committed_read, control, finds, first, focuses, hears, walk,
};
use crate::tests::msaa::{MSAA_READ, client, drawn, msaa_focus, object};
use crate::tests::rig::{Did, Rig};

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
    reader_ends(&mut rig);
    launches(&mut rig);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    crate::tests::inputs::refinds(&mut rig, 9, 1).nothing();
    draws(&mut rig);
    assert_eq!(rig.until, Some(stops_at(&[1, 2, 3])));
    let met = ended_at(ReaderCrossingWalkEnd::Before(1));
    assert_eq!(drawn_read(&mut rig, met), ["drop stale 1", "say c21"]);
    let ancestry = held(&mut rig).ancestry;
    assert_eq!(ancestry[1..], live(3, None, &[4, 2, 3]).ancestry[1..]);
    assert_eq!(rig.decided(), ENDED);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// As the event's (`refused.rs`): a parent not found commits the focus alone,
/// a due passed commits nothing, and a broken rule ends the job logged.
#[test]
fn a_drawn_focus_whose_walk_read_no_ancestry_commits_by_its_failure() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    draws(&mut rig);
    let gone = StepOutcome::NotThere(Missing::Object);
    let said = [
        "drop stale 1",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c21",
    ];
    assert_eq!(drawn_read(&mut rig, gone), said);
    assert_eq!(held(&mut rig).ancestry.len(), 1);
    let gave_up: &[&str] = &["gave up focus after waiting: GaveUp(Step(Failed(Defect)))"];
    for (failure, logged) in [
        (Failure::PastDue, &[] as &[&str]),
        (Failure::Defect, gave_up),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        let before = held(&mut rig).ancestry;
        draws(&mut rig);
        drawn_read(&mut rig, StepOutcome::Failed(failure)).nothing();
        assert_eq!(held(&mut rig).ancestry, before);
        assert_eq!(rig.decided(), logged);
    }
}

/// The listener's part of a walk stands however the rest of it, through an MSAA
/// window, failed: the focus was read whole, so it is said, and with it the
/// ancestor the listener took. No failure of the rest is logged by Core.
#[test]
fn a_walk_whose_rest_fails_commits_the_listeners_part() {
    let fails = [
        StepOutcome::NotThere(Missing::Object),
        StepOutcome::Failed(Failure::PastDue),
        StepOutcome::Failed(Failure::Defect),
    ];
    for failed in fails {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        assert_eq!(focuses(&mut rig, 4, 1), [EVENT_READ]);
        let msaa = ReaderCrossingWalkEnd::Msaa(WindowHandle::of::<5>());
        assert_eq!(hears(&mut rig, 4, 1, &[6], msaa), [MSAA_READ]);
        let mut focus = control(4, 1);
        focus.node = fixtures::node(104, 1);
        let read = StepOutcome::Done(Done::Read(as_found(focus)));
        let did = rig.answer(APP, answered([read, failed]));
        assert_eq!(
            did,
            [
                "ask 40 Follow",
                "drop stale 1",
                "work FocusWindow(Foreground)",
                "cancel 40 Withdrawn",
                "stop all speech",
                "say c4"
            ]
        );
        assert_eq!(held(&mut rig), live(3, Some(4), &[4, 6]));
    }
}
