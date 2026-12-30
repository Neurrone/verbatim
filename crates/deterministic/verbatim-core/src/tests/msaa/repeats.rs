//! An MSAA focus that repeats the last one accepted, or is not the focused
//! object.

use verbatim_model::WindowHandle;
use verbatim_model::objects::{MsaaIds, objid};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{State, StateSet};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::fixtures;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use super::items::{SAID, focused_as, item};
use super::{answers, candidate, client, drawn, msaa_focus, object, object_committed, unread};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::tests::APP;
use crate::tests::drain::{front_is, ids, reads, win};
use crate::tests::inputs::{self, first, focuses};
use crate::tests::rig::{Did, Rig};
use crate::tests::startup::{FOCUS_READ, READS, answered, program, started};
use crate::{Input, WindowRead, WorkDone};

/// Commits the MSAA focus on `ids`, in a window whose class says MSAA, its
/// object read as node `number`.
#[track_caller]
pub(in crate::tests) fn takes(rig: &mut Rig, ids: MsaaIds, number: u64) -> Did {
    assert_eq!(msaa_focus(rig, ids, "Edit"), ["ask 40 Read"]);
    drawn(rig, number, ids);
    let climbs = Some("Container None Some(Steps(99))");
    assert_eq!(rig.ends_at.as_deref(), climbs);
    answers(
        rig,
        vec![
            crate::tests::inputs::committed_read(object(number, ids, true)),
            crate::tests::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
        ],
    )
}

#[test]
fn an_msaa_focus_that_repeats_the_last_one_accepted_is_dropped_after_its_read() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(takes(&mut rig, client(0), 20), object_committed("c20"));
    assert_eq!(msaa_focus(&mut rig, client(0), "Edit"), ["ask 40 Read"]);
    let again = vec![Done::Read(candidate(21, client(0), true))];
    assert_eq!(answers(&mut rig, again), [""; 0]);
    assert_eq!(rig.decided(), ["repeat"]);
}

/// A page's focus read at startup by `accFocus`, which gives no event ids, holds
/// the ids its own focus event names: its window's client object and its unique
/// id (`NVDAObjects/IAccessible/__init__.py` 829 to 838). So that event, coming
/// after, repeats it (863 to 872); another object's does not.
#[test]
fn a_focus_event_on_the_page_object_read_at_startup_is_a_repeat() {
    for (unique_id, repeated) in [(-7, true), (-8, false)] {
        let (mut rig, did) = started();
        assert_eq!(did, [READS]);
        assert_eq!(
            answered(&mut rig, program("MozillaWindowClass")),
            FOCUS_READ
        );
        rig.read.take().expect("a read was asked");
        let candidate = |number, event, unique_id| {
            let focused = PropertyValue::States(StateSet::new().with(State::Focused));
            let states = inputs::has(PropertyId::States, focused);
            let values = inputs::answers::<crate::features::CandidateRead>([states]);
            let read = fixtures::node_read(number, 9, values);
            vec![Done::Read(super::ia2(read, event, unique_id))]
        };
        let asked = answers(&mut rig, candidate(20, None, -7));
        assert_eq!(asked, ["ask 40 Read Ancestors"]);
        let read = fixtures::node_read(20, 9, inputs::control_of(20, []));
        let read = inputs::committed_read(super::ia2(read, None, -7));
        let walk = inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
        let did = answers(&mut rig, vec![read, walk]);
        let committed = [
            "work FocusWindow(Foreground)",
            "ready",
            "stop all speech",
            "say c20",
        ];
        assert_eq!(did, committed);
        let ids = client(unique_id);
        let did = msaa_focus(&mut rig, ids, "MozillaWindowClass");
        assert_eq!(did, ["ask 40 Read"]);
        let did = answers(&mut rig, candidate(21, Some(ids), unique_id));
        let (expected, decided): (&[&str], &[&str]) = if repeated {
            (&[], &["repeat"])
        } else {
            (&["ask 40 Read Ancestors"], &[])
        };
        assert_eq!(did, expected, "{unique_id}");
        assert_eq!(rig.decided(), decided, "{unique_id}");
    }
}

/// A window that no reader reads comes to the front and the user returns to the
/// item with no key: the window's foreground is refused, but the item is said
/// again, since the user was elsewhere (ADR 0004, "MSAA candidates").
#[test]
fn an_item_is_said_again_after_an_ignored_or_unserved_window_came_to_the_front() {
    const ELSEWHERE: u64 = 30;
    for (read, refused) in [
        (WindowRead::Ignored, "refused Ignored"),
        (WindowRead::Unserved, "refused Unserved"),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(focused_as(&mut rig, 20, item(20)), SAID);
        rig.decided();
        let front = win(EventKind::Foreground, ids(ELSEWHERE, objid::WINDOW, 0));
        rig.heard(front).nothing();
        assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
        assert_eq!(front_is(&mut rig, ELSEWHERE), [reads(&[ELSEWHERE])]);
        let work = rig.work.expect("the window's facts were asked");
        let done = WorkDone::Acceptance(vec![(WindowHandle::of::<ELSEWHERE>(), read)]);
        rig.step(Input::worked(work, Ok(done))).nothing();
        // Twice, since the limiter gives a foreground two places.
        assert_eq!(rig.decided(), [refused, refused]);
        assert_eq!(focused_as(&mut rig, 29, item(29)), SAID, "{refused}");
    }
}

/// The review's list sequence: a list's focus on its item 3 is taken, and
/// a later focus redirected to item 3 again, which reads another name, is no
/// repeat, since a list gives a deleted item's child id to the next item.
#[test]
fn a_focus_redirected_to_the_child_last_accepted_is_no_repeat() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(takes(&mut rig, client(3), 20), object_committed("c20"));
    let again = object_committed("c21");
    assert_eq!(takes(&mut rig, client(3), 21), again);
}

#[test]
fn a_ui_automation_focus_is_never_a_repeat_of_an_msaa_one() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(
        takes(&mut rig, client(0), 20),
        [
            "drop stale 1",
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c20"
        ]
    );
    // Control 1 again, which the listener's check says still has the focus.
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
}

/// NVDA's `shouldAllowIAccessibleFocusEvent`
/// (`NVDAObjects/IAccessible/__init__.py` 874 to 892): the object's own
/// states, then, only when it is not focused, its ancestors' states read
/// live up to the top, whatever ancestry is held: taken when one is focused,
/// refused when none is or the walk fails.
#[test]
fn an_msaa_focus_is_taken_only_if_it_or_an_ancestor_read_up_to_the_top_is_focused() {
    // Focused itself: no walk, and taken.
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(takes(&mut rig, client(0), 20), object_committed("c20"));
    assert_eq!(rig.decided(), [""; 0]);
    // Not focused, with a focus committed: its ancestors read live from the
    // top, not up to the ancestry held.
    for above in [Some(true), Some(false), None] {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        assert_eq!(msaa_focus(&mut rig, client(3), "Edit"), ["ask 40 Read"]);
        let unfocused = vec![Done::Read(candidate(20, client(3), false))];
        assert_eq!(answers(&mut rig, unfocused), ["ask 40 Ancestors"]);
        assert_eq!(rig.until.as_deref(), Some("[]"));
        assert_eq!(
            rig.ends_at.as_deref(),
            Some("Parent Some(HasState(Focused)) Some(Steps(99))")
        );
        let walked = if let Some(focused) = above {
            let end = if focused {
                ReaderCrossingWalkEnd::Matched
            } else {
                ReaderCrossingWalkEnd::Exhausted
            };
            answers(
                &mut rig,
                vec![crate::tests::inputs::walk(vec![unread(1), unread(2)], end)],
            )
        } else {
            let failed = StepOutcome::NotThere(verbatim_protocol::peer::batch::Missing::Object);
            rig.answer(APP, crate::tests::inputs::answered([failed]))
        };
        let (taken, logged): (&[&str], &[&str]) = if above == Some(true) {
            (&[super::MSAA_READ], &[])
        } else {
            (&[], &["refused NotFocused"])
        };
        assert_eq!(walked, taken, "{above:?}");
        assert_eq!(rig.decided(), logged, "{above:?}");
    }
}
