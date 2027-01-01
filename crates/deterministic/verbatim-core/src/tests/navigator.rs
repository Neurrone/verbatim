//! The navigator: what it follows, and what its commands say.

use verbatim_model::objects::MsaaIds;
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use super::APP;
use super::inputs::{NodeRead, committed_read, first, gains, joined, refinds, walk};
use super::msaa::items::{focused_as, item};
use super::msaa::{answers, candidate, client, drawn, msaa_focus, object};
use super::rig::Rig;
use crate::Core;

/// Whether the navigator is on the focus's own entry.
fn on_focus(rig: &Rig) -> bool {
    rig.reducer.core().navigator_is_focus()
}

/// The navigator leaves the focus for its outermost ancestor.
#[track_caller]
fn leaves(rig: &mut Rig) {
    rig.reducer.change_ahead(Core::navigate_to_outermost);
    assert!(!on_focus(rig));
}

/// `setFocusObject` and the `setNavigatorObject` it calls (`api.py` 189 to 190).
#[test]
fn the_navigator_goes_to_each_focus_committed() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert!(on_focus(&rig));
    leaves(&mut rig);
    let met = (&[][..], ReaderCrossingWalkEnd::Before(1));
    assert_eq!(gains(&mut rig, 4, met, 4), joined(&[1], "c4"));
    assert!(on_focus(&rig));
}

/// Commits the MSAA focus on `read`, node 20, in one ancestor, and the navigator leaves it.
#[track_caller]
fn left_for_above(ids: MsaaIds, read: NodeRead) -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(msaa_focus(&mut rig, ids, "Edit"), ["ask 40 Read"]);
    drawn(&mut rig, 20, ids);
    let above = vec![object(21, client(7), false)];
    let above = walk(above, ReaderCrossingWalkEnd::Exhausted);
    let did = answers(&mut rig, vec![committed_read(read), above]);
    assert_eq!(did.said().len(), 1);
    leaves(&mut rig);
    rig
}

/// NVDA makes the later object of a repeat its focus, though it says nothing of it.
#[test]
fn the_navigator_goes_back_to_a_focus_read_again_as_it_was() {
    let mut rig = left_for_above(client(3), item(20));
    assert_eq!(focused_as(&mut rig, 22, item(22)), [""; 0]);
    assert_eq!(rig.decided(), ["repeat"]);
    assert!(on_focus(&rig));
}

/// One refused as it arrives becomes no focus (`IAccessibleHandler/__init__.py` 863 to
/// 872), and moves nothing.
#[test]
fn the_navigator_stays_where_it_is_at_a_focus_event_refused() {
    let focus = client(0);
    let mut rig = left_for_above(focus, object(20, focus, true));
    assert_eq!(msaa_focus(&mut rig, focus, "Edit"), ["ask 40 Read"]);
    let again = vec![Done::Read(candidate(22, focus, true))];
    answers(&mut rig, again).nothing();
    assert_eq!(rig.decided(), ["repeat"]);
    assert!(!on_focus(&rig));
}

/// The navigator stays on the focus whose reader ended, and both have its node again.
#[test]
fn the_navigator_is_on_the_focus_through_its_reader_s_end() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    rig.outpost_ends(APP).nothing();
    assert!(on_focus(&rig));
    assert_eq!(rig.outpost_runs_again(APP), ["ask 40 Read"]);
    assert_eq!(refinds(&mut rig, 1, 1), ["ask 40 Follow"]);
    assert!(on_focus(&rig));
}
