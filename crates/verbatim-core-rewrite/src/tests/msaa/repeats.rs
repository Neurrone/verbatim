//! An MSAA focus that repeats the last one accepted, or is not the focused
//! object.

use verbatim_model::objects::MsaaIds;
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use super::{answers, candidate, client, drawn, msaa_focus, object, object_committed, unread};
use crate::tests::APP;
use crate::tests::inputs::{first, focuses};
use crate::tests::rig::{Did, Rig};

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
            Done::Read(object(number, ids, true)),
            crate::tests::inputs::no_text_of(object(number, ids, true)),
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

/// The review's list sequence: a list's focus on its item 3 is taken, and
/// a later focus redirected to item 3 again is no repeat, since a list
/// gives a deleted item's child id to the next item.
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
