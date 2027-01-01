//! The commit's foreground steps, NVDA's `doPreGainFocus` at a focus difference
//! level of 1 or less (`eventHandler.py` 395 to 413): the
//! window in front read as the foreground object, then speech cut, and the
//! foreground object's speech kept as current.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{NoAnswer, ProcessKey, PropertyReads, fixtures};

use super::APP;
use super::inputs::{NodeRead, answered, control, control_of, has, walk, windowed};
use super::inputs::{finds, focuses, gains, hears, identified};
use super::rig::{Did, Rig};
use crate::Peer;
use crate::machinery::jobs::work::FocusWindowRead;

/// The application's UI Automation window 1, in front.
fn in_front() -> FocusWindowRead {
    crate::tests::rig::in_front(
        fixtures::window_of_class(1, "RAIL_WINDOW"),
        crate::tests::rig::named(ProcessKey::Run(fixtures::RUN)),
    )
}

/// The application answers the read of the window in front: its focused
/// element, control `number`.
#[track_caller]
fn reads_in_front(rig: &mut Rig, number: u64) -> Did {
    let read = identified(number, 1, PropertyReads::default());
    let steps = [StepOutcome::Done(Done::Read(read))];
    rig.answer(APP, super::inputs::answered(steps))
}

/// Control 3 focused inside control 2, with window 1 in front, whose focused
/// element is control 3: the foreground steps read it before they cut speech,
/// and it is the foreground object, not the outermost control 2, so its speech
/// is kept when a focus in the same top-level window leaves it off the ancestry.
#[test]
fn the_window_in_front_is_the_foreground_object_whose_speech_is_kept() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.in_front = Some(in_front());
    let did = gains(&mut rig, 3, (&[2], ReaderCrossingWalkEnd::Exhausted), 3);
    let read = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "ask 40 Read",
    ];
    assert_eq!(did, read);
    assert_eq!(reads_in_front(&mut rig, 3), ["stop all speech", "say c3"]);
    assert!(rig.read(|core| core.holders.foreground().is_set()));
    // A walk that ends at a process boundary in the same top-level window
    // commits at a deeper level: no foreground steps, and control 3's
    // speech, though off the ancestry, is the foreground object's.
    let did = gains(
        &mut rig,
        4,
        (&[], ReaderCrossingWalkEnd::ProcessBoundary),
        4,
    );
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
/// the ancestry as the foreground object, NVDA's fallback, logged: window 5,
/// above control 2, so the speech of its entry is kept when a focus in the
/// same top-level window leaves both off the ancestry, and that of the focus
/// is not.
#[test]
fn a_window_in_front_gone_leaves_the_outermost_entry_the_foreground_object() {
    let mut rig = Rig::listening_with(&[APP]);
    let mut did = focuses(&mut rig, 3, 1);
    let titled = [
        has(PropertyId::Role, PropertyValue::Role(Role::Window)),
        has(PropertyId::IsContent, PropertyValue::Flag(true)),
    ];
    let above = vec![control(2, 1), identified(5, 1, control_of(5, titled))];
    let steps = [
        Done::Read(control(3, 1)),
        walk(above, ReaderCrossingWalkEnd::Exhausted),
    ];
    did.push(rig.answer(Peer::Listener, answered(steps.map(StepOutcome::Done))));
    did.push(finds(&mut rig, 3, 1));
    let cut = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c5 Window",
        "say c3",
    ];
    assert_eq!(did, cut);
    let gone = crate::machinery::reducer::NoObject::Gone;
    assert_eq!(std::mem::take(&mut rig.no_foreground), [gone]);
    assert!(rig.read(|core| core.holders.foreground().is_set()));
    let did = gains(
        &mut rig,
        4,
        (&[], ReaderCrossingWalkEnd::ProcessBoundary),
        4,
    );
    let joined = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "drop stale 2",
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
    let failed = |from| ReaderCrossingWalkEnd::ParentFailed {
        why: NoAnswer::Gone,
        from,
    };
    let cases = [
        (
            "the walk at the top",
            1,
            ReaderCrossingWalkEnd::Exhausted,
            true,
        ),
        (
            "a parent failed with nowhere to go on",
            1,
            failed(None),
            true,
        ),
        (
            "a parent failed at the top-level window",
            1,
            failed(Some(WindowHandle::of::<1>())),
            true,
        ),
        (
            "another top-level window",
            2,
            ReaderCrossingWalkEnd::ProcessBoundary,
            true,
        ),
        (
            "the same top-level window",
            1,
            ReaderCrossingWalkEnd::ProcessBoundary,
            false,
        ),
        (
            "the most a walk takes",
            1,
            ReaderCrossingWalkEnd::Most,
            true,
        ),
    ];
    for (case, window, end, steps) in cases {
        let mut rig = Rig::listening_with(&[APP]);
        super::inputs::first(&mut rig);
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
        let logged: &[&str] = if end == ReaderCrossingWalkEnd::Most {
            &[NEVER_ENDING]
        } else {
            &[]
        };
        assert_eq!(rig.decided(), logged, "{case}");
    }
}

/// What Core logs of an ancestry that took the most ancestors it may, its
/// outermost entry a control with no role or window class.
const NEVER_ENDING: &str = "never ending ancestry None None";

/// The desktop window, a ghost or a hung window in front is read plain by
/// the focus listener, as NVDA's `objectInForeground` makes a plain
/// `Window` of each (`NVDAObjects/window/__init__.py` 84 to 98), so no
/// program is asked.
#[test]
fn a_plain_window_in_front_is_read_by_the_listener() {
    let fronts = [
        FocusWindowRead::Desktop(WindowHandle::of::<5>()),
        FocusWindowRead::Ghost {
            window: WindowHandle::of::<5>(),
            stands_for: WindowHandle::of::<9>(),
        },
        FocusWindowRead::Hung(WindowHandle::of::<5>()),
    ];
    for front in fronts {
        let mut rig = Rig::listening_with(&[APP]);
        rig.in_front = Some(front.clone());
        let did = gains(&mut rig, 3, (&[], ReaderCrossingWalkEnd::Exhausted), 3);
        let read = [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "ask Listener Read",
        ];
        assert_eq!(did, read, "{front:?}");
        let did = rig.answer(Peer::Listener, super::inputs::node_found(5));
        assert_eq!(did, ["stop all speech", "say c3"], "{front:?}");
    }
}

/// Commits control 1 in window 5, a child of the top-level window 1, its
/// walk ended at `end` with nothing above it.
#[track_caller]
fn commits_in_a_child(rig: &mut Rig, end: ReaderCrossingWalkEnd) {
    let in_child = |read: NodeRead| {
        windowed(read, |window| {
            window.top_level = WindowHandle::of::<1>();
            window.root_owner = WindowHandle::of::<1>();
        })
    };
    let mut did = focuses(rig, 1, 5);
    let walk = super::inputs::walk(Vec::new(), end);
    let steps = vec![
        StepOutcome::Done(Done::Read(in_child(super::inputs::control(1, 5)))),
        StepOutcome::Done(walk),
    ];
    did.push(rig.answer(crate::Peer::Listener, super::inputs::answered(steps)));
    let mut found = in_child(identified(1, 5, crate::sim::no_properties()));
    found.node = in_child_node(&found, 101);
    did.push(rig.answer(
        APP,
        super::inputs::answered(vec![StepOutcome::Done(Done::Read(found))]),
    ));
    assert_eq!(did, super::inputs::FOUND);
}

/// An ancestry that ended below its top-level window, at a process boundary,
/// holds nothing a later walk to the desktop meets; NVDA's chain went on to
/// that window, so a focus whose walk reaches the desktop in the same
/// top-level window is deeper than 1, and runs no foreground steps.
#[test]
fn a_walk_to_the_desktop_under_an_ancestry_cut_at_a_process_boundary_is_deeper() {
    let mut rig = Rig::listening_with(&[APP]);
    commits_in_a_child(&mut rig, ReaderCrossingWalkEnd::ProcessBoundary);
    // Control 4 in the top-level window 1, its walk at the desktop.
    let mut did = focuses(&mut rig, 4, 1);
    did.push(hears(&mut rig, 4, 1, &[], ReaderCrossingWalkEnd::Exhausted));
    did.push(finds(&mut rig, 4, 1));
    let deeper = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "say c4",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, deeper);
}

/// An ancestry that took the most ancestors it may has the desktop above its
/// outermost entry, whatever that one's window, so a focus whose walk
/// reaches the desktop in the same top-level window meets only the desktop,
/// NVDA's level of 1, and the foreground steps run: also when a focus
/// between joined that ancestry.
#[test]
fn a_walk_to_the_desktop_under_an_ancestry_of_the_most_ancestors_meets_the_desktop_alone() {
    for joined in [false, true] {
        let mut rig = Rig::listening_with(&[APP]);
        commits_in_a_child(&mut rig, ReaderCrossingWalkEnd::Most);
        assert_eq!(rig.decided(), [NEVER_ENDING]);
        if joined {
            let mut did = focuses(&mut rig, 2, 1);
            did.push(hears(&mut rig, 2, 1, &[], ReaderCrossingWalkEnd::Before(0)));
            did.push(finds(&mut rig, 2, 1));
            let inside = [
                "ask Listener Read Ancestors",
                "ask 40 Read",
                "ask 40 Follow",
                "say c2",
                "cancel 40 Withdrawn",
            ];
            assert_eq!(did, inside);
            assert_eq!(rig.decided(), [""; 0]);
        }
        let mut did = focuses(&mut rig, 4, 1);
        did.push(hears(&mut rig, 4, 1, &[], ReaderCrossingWalkEnd::Exhausted));
        did.push(finds(&mut rig, 4, 1));
        let mut at_the_desktop = vec![
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
        ];
        // Control 1 is the foreground object, whose speech is kept.
        at_the_desktop.extend(joined.then_some("drop stale 2"));
        at_the_desktop.extend([
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c4",
        ]);
        assert_eq!(did, at_the_desktop, "{joined}");
    }
}

/// Two walks in one top-level window that met nothing, where only the desktop
/// is in both of NVDA's chains (`api.py` 109 to 147), so the level is 1 and
/// the foreground steps run: a walk that takes the most ancestors, over an
/// ancestry cut at a process boundary, has the desktop next; and an ancestry
/// that took the most ancestors below that window never held the window, which
/// a walk ended at a process boundary or a plain window goes on to.
#[test]
fn a_chain_of_the_most_ancestors_meets_one_cut_below_its_top_at_the_desktop_alone() {
    use ReaderCrossingWalkEnd::{Most, PlainFrom, ProcessBoundary};
    let cases = [
        (ProcessBoundary, Most),
        (Most, ProcessBoundary),
        (Most, PlainFrom(WindowHandle::of::<6>())),
    ];
    for (old, new) in cases {
        let mut rig = Rig::listening_with(&[APP]);
        commits_in_a_child(&mut rig, old);
        let mut did = focuses(&mut rig, 4, 1);
        did.push(hears(&mut rig, 4, 1, &[], new));
        did.push(finds(&mut rig, 4, 1));
        let at_the_desktop = [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c4",
        ];
        assert_eq!(did, at_the_desktop, "{old:?} {new:?}");
        // Each case has one walk of the most ancestors.
        assert_eq!(rig.decided(), [NEVER_ENDING], "{old:?} {new:?}");
    }
}

/// The node `number` of the outpost, in `read`'s window.
fn in_child_node(read: &NodeRead, number: u64) -> verbatim_protocol::peer::ReaderNodeRef {
    let id = verbatim_protocol::peer::Id::mint(verbatim_protocol::peer::Keeper::Root, number);
    verbatim_protocol::peer::ReaderNodeRef::Uia(verbatim_protocol::peer::ReaderRef::sent(
        id,
        read.node.window(),
    ))
}
