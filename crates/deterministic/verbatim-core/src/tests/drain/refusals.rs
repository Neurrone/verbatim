//! The events a drain refuses or drops, and a candidate whose read fails.

use verbatim_model::objects::objid;
use verbatim_model::{HANDLING_DEADLINE, Pid, WindowHandle};
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{EventKind, Outcome, ProcessKey, ProcessRun, fixtures};

use super::{
    CANDIDATE, FRONT, READ, TOP, accepts, candidate_of, holding, ids, reads, reads_node,
    reads_object, told, under_top,
};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::tests::APP;
use crate::tests::inputs::{self, activated};
use crate::tests::msaa::{answers, candidate, client, object_committed, unread};
use crate::tests::rig::{Did, Rig};
use crate::{Defect, Input};

/// A failed read of the window in front, which `GetForegroundWindow`
/// never gives, is a defect, and ends the deferral: the drain takes its
/// events at once.
#[test]
fn a_failed_read_of_the_window_in_front_is_a_defect_and_ends_the_deferral() {
    let mut rig = Rig::listening_with(&[APP]);
    told(&mut rig, EventKind::Foreground, FRONT).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    let work = rig.work.expect("a work was begun");
    rig.defects.push(Defect::ForegroundFailed);
    let did = rig.step(Input::worked(work, Err(crate::WorkFailed::Failed)));
    assert_eq!(did, [reads(&[TOP])]);
    assert_eq!(accepts(&mut rig, &[TOP]), [CANDIDATE]);
    assert_eq!(reads_object(&mut rig, 30, FRONT), object_committed("c30"));
    assert_eq!(rig.decided(), ["skipped"]);
}

/// A read of the window in front that is left is no fault of the shell: it
/// ends the deferral, and logs no defect.
#[test]
fn a_read_of_the_window_in_front_that_is_left_is_no_defect() {
    let mut rig = Rig::listening_with(&[APP]);
    told(&mut rig, EventKind::Foreground, FRONT).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    let did = rig.pass(HANDLING_DEADLINE);
    assert_eq!(did, [reads(&[TOP])]);
    // The drain's own time is over with the read's.
    accepts(&mut rig, &[TOP]).nothing();
    let late = "refused Unread(Unanswered(NotResponding))";
    assert_eq!(rig.decided(), ["left work 1", late, "refused Due"]);
}

/// The drain's failures, each a fate logged on the event's trace:
/// a window gone
/// by its read drops its event.
#[test]
fn an_event_whose_window_is_gone_is_dropped() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        told(&mut rig, EventKind::MsaaFocus, client(0)),
        [reads(&[9])]
    );
    let work = rig.work.expect("a work was begun");
    let gone =
        crate::WorkDone::Acceptance(vec![(WindowHandle::of::<9>(), crate::WindowRead::Gone)]);
    rig.step(Input::worked(work, Ok(gone))).nothing();
    assert_eq!(rig.decided(), ["dropped WindowGone"]);
}

/// The shell answers the acceptance work of window 9 with `read`: what
/// Core did.
#[track_caller]
fn read_as(rig: &mut Rig, read: crate::WindowRead) -> Did {
    let work = rig.work.expect("a work was begun");
    let done = crate::WorkDone::Acceptance(vec![(WindowHandle::of::<9>(), read)]);
    rig.step(Input::worked(work, Ok(done)))
}

/// A window of an ignored process, or one whose program cannot be named,
/// refuses its event: the drain reads what the listener once read.
#[test]
fn an_event_of_an_ignored_or_unserved_window_is_refused() {
    for (read, refused) in [
        (crate::WindowRead::Ignored, "refused Ignored"),
        (crate::WindowRead::Unserved, "refused Unserved"),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        let did = told(&mut rig, EventKind::MsaaFocus, client(0));
        assert_eq!(did, [reads(&[9])]);
        read_as(&mut rig, read).nothing();
        assert_eq!(rig.decided(), [refused]);
    }
}

/// A caret shown in such a window, or in one that is gone, is refused too,
/// though one in a window read is taken unjudged while there is a last queued
/// focus.
#[test]
fn a_caret_shown_in_a_window_that_is_not_read_is_refused() {
    for (read, refused) in [
        (crate::WindowRead::Ignored, "refused Ignored"),
        (crate::WindowRead::Unserved, "refused Unserved"),
        (crate::WindowRead::Gone, "dropped WindowGone"),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        super::msaa_focus_committed(&mut rig);
        rig.decided();
        let caret = ids(9, objid::CARET, 0);
        told(&mut rig, EventKind::Show, caret).nothing();
        assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
        read_as(&mut rig, read).nothing();
        assert_eq!(rig.decided(), [refused]);
    }
}

/// A hung window's events are refused, as NVDA's `winEventToNVDAEvent`
/// drops an event whose window `isHungAppWindow` names
/// (`IAccessibleHandler/__init__.py`), and its hang is queued once in their
/// place, which says nothing.
#[test]
fn a_hung_windows_events_are_refused() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::NameChange, client(1)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    let hung = crate::WindowRead::Hung {
        facts: under_top(9),
        program: crate::tests::rig::named(ProcessKey::Run(fixtures::RUN)),
    };
    read_as(&mut rig, hung).nothing();
    assert_eq!(rig.decided(), ["refused Hung", "refused Hung"]);
    let hang = crate::probe::Happened::new(EventKind::HungWindow, None);
    assert_eq!(rig.reducer.core().features.probe.told(), [hang]);
}

/// The mouse pointer's name change is refused, its name being its shape,
/// as NVDA's `winEventToNVDAEvent` drops it (`IAccessibleHandler/__init__.py`).
#[test]
fn a_name_change_of_the_mouse_pointer_is_refused() {
    let mut rig = Rig::listening_with(&[APP]);
    told(&mut rig, EventKind::NameChange, ids(9, objid::CURSOR, 0)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    accepts(&mut rig, &[9]).nothing();
    assert_eq!(rig.decided(), ["refused Cursor"]);
}

/// A program first seen by the drain's read of its window is recorded and
/// its outpost started, as the listener's `Process` records one.
#[test]
fn a_program_first_seen_by_the_drains_read_is_recorded() {
    let mut rig = Rig::listening_with(&[APP]);
    let did = told(&mut rig, EventKind::MsaaFocus, client(0));
    assert_eq!(did, [reads(&[9])]);
    let read = crate::tests::rig::found(
        under_top(9),
        crate::tests::rig::named(ProcessKey::Run(ProcessRun {
            pid: Pid::of::<7000>(),
            created: 3,
        })),
    );
    assert_eq!(
        read_as(&mut rig, read),
        ["watch 7000 created 3", "open 7000", "launch Outpost"]
    );
}

/// Work that fails drops every event it was to read for, each logged.
#[test]
fn window_facts_never_read_drop_every_event_of_the_drain() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::NameChange, client(1)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    let work = rig.work.expect("a work was begun");
    rig.defects.push(Defect::AcceptanceFailed);
    rig.step(Input::worked(work, Err(crate::WorkFailed::Failed)))
        .nothing();
    assert_eq!(rig.decided(), ["dropped Unread", "dropped Unread"]);
}

/// A menu end held for the drain's end is dropped and logged with the
/// events after a run when their windows' second read fails.
#[test]
fn a_held_menu_end_is_logged_when_the_read_after_a_run_fails() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MenuEnd, client(1)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    told(&mut rig, EventKind::NameChange, client(2)).nothing();
    told(&mut rig, EventKind::ValueChange, client(3)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    // The focus's run is tried, then the name change queued, and the
    // value change's window is read again.
    assert_eq!(candidate_of(&mut rig, 20, client(0)), [reads(&[9])]);
    let work = rig.work.expect("a work was begun");
    rig.defects.push(Defect::AcceptanceFailed);
    assert_eq!(
        rig.step(Input::worked(work, Err(crate::WorkFailed::Failed))),
        [READ]
    );
    assert_eq!(reads_node(&mut rig, 20, client(0)), object_committed("c20"));
    // The value change and the menu end held for the end.
    assert_eq!(rig.decided(), ["dropped Unread", "dropped Unread"]);
}

/// A newer focus whose read fails, or which reads as not focused, is refused, and
/// the older is tried and taken.
#[test]
fn a_newer_focus_refused_at_its_read_leaves_the_older_taken() {
    // Not focused itself, so its ancestors' states are read, and none is focused.
    let unfocused = |rig: &mut Rig| {
        let read = vec![Done::Read(candidate(21, client(3), false))];
        assert_eq!(answers(rig, read), ["ask 40 Ancestors"]);
        let above = inputs::walk(vec![unread(5)], ReaderCrossingWalkEnd::Exhausted);
        answers(rig, vec![above])
    };
    let failed = |rig: &mut Rig| rig.answer(APP, Outcome::NotThere);
    let refusals: [(fn(&mut Rig) -> Did, &str); 2] = [
        (failed, "refused Unread(Unanswered(NotThere))"),
        (unfocused, "refused NotFocused"),
    ];
    for (refuses, refused) in refusals {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
        told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
        told(&mut rig, EventKind::MsaaFocus, client(3)).nothing();
        let did = rig.answer(APP, activated());
        assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
        assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
        rig.read = None;
        assert_eq!(refuses(&mut rig), [CANDIDATE], "{refused}");
        let did = reads_object(&mut rig, 20, client(0));
        assert_eq!(did, object_committed("c20"), "{refused}");
        assert_eq!(rig.decided(), [refused]);
    }
}

/// A candidate's ask that the application did not answer by the drain's
/// due leaves the older ones refused unasked.
#[test]
fn a_candidate_unanswered_past_the_due_leaves_the_older_refused() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    told(&mut rig, EventKind::MsaaFocus, client(3)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    // Core withdraws the ask at its deadline, which is the drain's due.
    let passed = rig.pass(verbatim_model::HANDLING_DEADLINE);
    assert_eq!(passed, ["cancel 40 Withdrawn"]);
    let decided = ["refused Unread(Unanswered(NotResponding))", "refused Due"];
    assert_eq!(rig.decided(), decided);
}

/// Of one thread's flood of events the drain takes the newest ten and the
/// focus's own, however old, and logs each of the others.
#[test]
fn an_event_over_the_threads_limit_is_logged_unless_it_is_the_focuss() {
    let mut rig = Rig::listening_with(&[APP]);
    super::msaa_focus_committed(&mut rig);
    for child in 0..=11 {
        told(&mut rig, EventKind::ValueChange, client(child)).nothing();
    }
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    // The oldest, the focus's own, has its value read.
    assert_eq!(accepts(&mut rig, &[9]), ["ask 40 Read"]);
    assert_eq!(rig.decided(), ["capped"]);
}
