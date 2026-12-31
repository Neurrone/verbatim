//! The menu and switch events that a drain holds for its end.

use std::time::Duration;

use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State, StateSet, WindowHandle};
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::{EventKind, fixtures};

use super::{
    CANDIDATE, READ, TOP, accepts, candidate_of, holding, last_focus, msaa_focus_committed, reads,
    reads_node, told, win,
};
use crate::Input;
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::machinery::queue::last_focus::{
    CaretEvents, CaretTarget, LastQueuedFocus, QueuedObject,
};
use crate::tests::APP;
use crate::tests::inputs::{self, NodeRead, activated, has};
use crate::tests::msaa::{answers, client, object_committed};
use crate::tests::rig::Rig;

/// The menu `ids` with `states`, as a candidate's read answers it: the
/// outpost's node `number`.
fn menu(number: u64, ids: MsaaIds, states: StateSet) -> NodeRead {
    let read = inputs::answers::<crate::features::CandidateRead>([
        has(PropertyId::Role, PropertyValue::Role(Role::Menu)),
        has(PropertyId::States, PropertyValue::States(states)),
    ]);
    inputs::addressed(fixtures::node_read(number, ids.window.get(), read), ids)
}

/// NVDA's `processMenuStartWinEvent` (`IAccessibleHandler/__init__.py` 940
/// to 974): a menu start with no valid focus before it in its batch is a
/// focus on the menu, queued with no tests but that it is a menu; a second
/// start on the same menu is queued again, since NVDA forces it past the
/// duplicate test (`processFocusNVDAEvent`, 762 to 783).
#[test]
fn a_menu_start_focuses_the_menu_each_time() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.starts();
    told(&mut rig, EventKind::MenuStart, client(1)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    rig.read = None;
    let did = answers(
        &mut rig,
        vec![Done::Read(menu(20, client(1), StateSet::new()))],
    );
    assert_eq!(did, [READ]);
    assert_eq!(reads_node(&mut rig, 20, client(1)), object_committed("c20"));
    assert_eq!(rig.decided(), [""; 0]);
    assert_eq!(
        rig.starts(),
        [
            "pump, no event, nowhere",
            "focus, menu start, window 9 of 40"
        ]
    );
    let queued = "object Some(Identity(Object { ids: EventIds { window: Some(WindowHandle(9)), object: -4, child: 1 }, held_child: Some(1) }))";
    assert_eq!(last_focus(&rig), queued);
    told(&mut rig, EventKind::MenuStart, client(1)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    rig.read = None;
    let did = answers(
        &mut rig,
        vec![Done::Read(menu(20, client(1), StateSet::new()))],
    );
    assert_eq!(did, [READ]);
    assert_eq!(reads_node(&mut rig, 20, client(1)), object_committed("c20"));
    assert_eq!(rig.decided(), [""; 0]);
}

/// Only an MSAA menu item needs no menu start after it, not a UI Automation
/// one (951 to 958), as the object with the focus read at a restart is.
#[test]
fn a_last_focus_is_a_menu_only_as_an_msaa_object() {
    let mut rig = Rig::listening_with(&[APP]);
    let mut is_menu = |identity, role| {
        rig.change(move |core| {
            let window = WindowHandle::of::<TOP>();
            let item =
                QueuedObject::unnamed(window, Some(role), CaretTarget::Judged(CaretEvents::Takes));
            LastQueuedFocus::set(core, item.with_identity(identity));
        })
        .nothing();
        rig.read(|core| core.queue.last_focus().is_menu())
    };
    let msaa = || verbatim_protocol::peer::Identity::object(client(1));
    let element = || {
        let of_listener = verbatim_protocol::peer::PeerGeneration(fixtures::request(2));
        fixtures::held(of_listener, fixtures::told(3)).identity()
    };
    assert!(is_menu(msaa(), Role::MenuItem));
    assert!(is_menu(msaa(), Role::Menu));
    assert!(!is_menu(msaa(), Role::Button));
    assert!(!is_menu(element(), Role::MenuItem));
}

/// A menu that takes the focus and starts in one batch is said once: its start
/// needs no handling after a valid focus on a menu (951 to 958).
#[test]
fn a_menu_start_after_a_focus_on_the_menu_is_skipped() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(1)).nothing();
    told(&mut rig, EventKind::MenuStart, client(1)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    let focused = StateSet::from_iter([State::Focused]);
    let read = vec![Done::Read(menu(20, client(1), focused))];
    assert_eq!(answers(&mut rig, read), [READ]);
    assert_eq!(rig.decided(), ["skipped"]);
}

/// A menu that starts after a focus on something else in its batch takes the
/// focus after it.
#[test]
fn a_menu_start_after_a_focus_on_no_menu_takes_the_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    told(&mut rig, EventKind::MsaaFocus, client(0)).nothing();
    told(&mut rig, EventKind::MenuStart, client(1)).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    assert_eq!(candidate_of(&mut rig, 20, client(0)), [CANDIDATE]);
    let read = vec![Done::Read(menu(21, client(1), StateSet::new()))];
    assert_eq!(answers(&mut rig, read), [READ]);
    let then = [&object_committed("c20")[..], &[READ.to_owned()]].concat();
    assert_eq!(reads_node(&mut rig, 20, client(0)), then);
    assert_eq!(reads_node(&mut rig, 21, client(1)), object_committed("c21"));
    assert_eq!(rig.decided(), [""; 0]);
}

/// Alt+Tab, or a popup menu, that ends with no focus event after it has the
/// focus read later, as a menu's end has (`startup.rs`).
#[test]
fn a_switch_or_a_popup_menu_that_ends_reads_the_focus_later() {
    for end in [EventKind::SwitchEnd, EventKind::PopupEnd] {
        let mut rig = Rig::listening_with(&[APP]);
        msaa_focus_committed(&mut rig);
        let did = rig.heard_pumped(win(end, client(0)));
        assert_eq!(did, [reads(&[9])], "{end:?}");
        accepts(&mut rig, &[9]).nothing();
        assert_eq!(rig.decided(), ["faked"], "{end:?}");
        let late = rig.pass(Duration::from_millis(50));
        assert_eq!(late, [crate::tests::startup::READS], "{end:?}");
    }
}

/// A menu that starts after a switch ended, in one drain, takes its place: the
/// menu takes the focus, and no focus is read later for the switch.
#[test]
fn a_newer_event_held_for_a_drains_end_takes_the_place_of_the_older() {
    let mut rig = Rig::listening_with(&[APP]);
    msaa_focus_committed(&mut rig);
    told(&mut rig, EventKind::SwitchEnd, client(0)).nothing();
    let did = rig.heard_pumped(win(EventKind::MenuStart, client(1)));
    assert_eq!(did, [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), [CANDIDATE]);
    let read = vec![Done::Read(menu(21, client(1), StateSet::new()))];
    assert_eq!(answers(&mut rig, read), [READ]);
    assert_eq!(rig.decided(), ["skipped"]);
}
