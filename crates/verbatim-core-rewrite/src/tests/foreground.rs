//! The commit's foreground steps, NVDA's `doPreGainFocus` at a focus
//! difference level of 1 or less (`eventHandler.py` 395 to 413;
//! `docs/design/live-focus.md`, section 6.4): the window in front read as
//! the foreground object, then speech cut, and the foreground object's
//! speech kept as current.

use verbatim_model::WindowHandle;
use verbatim_model::peer::batch::{Done, StepOutcome, WalkEnd};
use verbatim_model::peer::{NoAnswer, ProcessKey, PropertyReads, fixtures};

use super::{APP, Did, Rig, finds, focuses, gains, hears, identified};
use crate::Peer;
use crate::machinery::work::FocusWindowRead;

/// The application's UI Automation window 1, in front.
fn in_front() -> FocusWindowRead {
    FocusWindowRead::Program {
        facts: fixtures::window_of_class(1, "RAIL_WINDOW"),
        program: ProcessKey::Run(fixtures::RUN),
    }
}

/// The application answers the read of the window in front: its focused
/// element, control `number`.
#[track_caller]
fn reads_in_front(rig: &mut Rig, number: u64) -> Did {
    let read = identified(number, 1, PropertyReads::default());
    let steps = [StepOutcome::Done(Done::Read(read))];
    rig.answer(APP, super::answered(steps))
}

/// Control 3 focused alone, with window 1 in front, whose focused element
/// is control 3: the foreground steps read it before they cut speech, and
/// it is the foreground object, so its speech is kept when a focus in the
/// same top-level window leaves it off the line.
#[test]
fn the_window_in_front_is_the_foreground_object_whose_speech_is_kept() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.in_front = Some(in_front());
    let did = gains(&mut rig, 3, (&[], WalkEnd::Top), 3);
    let read = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "ask 40 Read",
    ];
    assert_eq!(did, read);
    assert_eq!(reads_in_front(&mut rig, 3), ["stop all speech", "say c3"]);
    assert!(rig.read(|core| core.foreground.is_set()));
    // A walk that ends at a process boundary in the same top-level window
    // commits at a deeper level: no foreground steps, and control 3's
    // speech, though off the line, is the foreground object's.
    let did = gains(&mut rig, 4, (&[], WalkEnd::ProcessBoundary), 4);
    let joined = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "say c4",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, joined);
}

/// A window in front that cannot be read leaves the outermost entry of
/// the line as the foreground object, NVDA's fallback, logged.
#[test]
fn a_window_in_front_gone_leaves_the_outermost_entry_the_foreground_object() {
    let mut rig = Rig::listening_with(&[APP]);
    let did = gains(&mut rig, 3, (&[], WalkEnd::Top), 3);
    let cut = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c3",
    ];
    assert_eq!(did, cut);
    let gone = crate::machinery::reducer::NoObject::Gone;
    assert_eq!(std::mem::take(&mut rig.no_foreground), [gone]);
    assert!(rig.read(|core| core.foreground.is_set()));
    let did = gains(&mut rig, 4, (&[], WalkEnd::ProcessBoundary), 4);
    let joined = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "say c4",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, joined);
}

/// The focus difference level the foreground steps run at: 1, so the steps
/// run, when the walk met nothing and NVDA's chain would reach the desktop,
/// or the top-level window changed; deeper otherwise.
#[test]
fn the_foreground_steps_run_when_the_walk_reaches_the_desktop_or_the_top_level_window_changes() {
    let failed = |from| WalkEnd::ParentFailed {
        why: NoAnswer::Gone,
        from,
    };
    let cases = [
        ("the walk at the top", 1, WalkEnd::Top, true),
        (
            "a parent failed with nowhere to go on",
            1,
            failed(None),
            true,
        ),
        (
            "a parent failed at the top-level window",
            1,
            failed(Some(WindowHandle(1))),
            true,
        ),
        (
            "another top-level window",
            2,
            WalkEnd::ProcessBoundary,
            true,
        ),
        (
            "the same top-level window",
            1,
            WalkEnd::ProcessBoundary,
            false,
        ),
    ];
    for (case, window, end, steps) in cases {
        let mut rig = Rig::listening_with(&[APP]);
        super::first(&mut rig);
        let mut did = focuses(&mut rig, 4, window);
        did.push(hears(&mut rig, 4, window, &[], end));
        did.push(finds(&mut rig, 4, window));
        let mut expected = vec![
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "drop stale 1",
        ];
        if steps {
            expected.extend(["work FocusWindow(Foreground)", "cancel 40 Withdrawn"]);
            expected.extend(["stop all speech", "say c4"]);
        } else {
            expected.extend(["say c4", "cancel 40 Withdrawn"]);
        }
        assert_eq!(did, expected, "{case}");
    }
}

/// The desktop window, a ghost or a hung window in front is read plain by
/// the focus listener, as NVDA's `objectInForeground` makes a plain
/// `Window` of each (`NVDAObjects/window/__init__.py` 84 to 98), so no
/// program is asked.
#[test]
fn a_plain_window_in_front_is_read_by_the_listener() {
    let fronts = [
        FocusWindowRead::Desktop(WindowHandle(5)),
        FocusWindowRead::Ghost {
            window: WindowHandle(5),
            stands_for: WindowHandle(9),
        },
        FocusWindowRead::Hung(WindowHandle(5)),
    ];
    for front in fronts {
        let mut rig = Rig::listening_with(&[APP]);
        rig.in_front = Some(front.clone());
        let did = gains(&mut rig, 3, (&[], WalkEnd::Top), 3);
        let read = [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "ask Listener Read",
        ];
        assert_eq!(did, read, "{front:?}");
        let did = rig.answer(Peer::Listener, super::node_found(5));
        assert_eq!(did, ["stop all speech", "say c3"], "{front:?}");
    }
}
