//! Suggestions, told by their parent's automation id: NVDA's
//! `SuggestionListItem` (`NVDAObjects/UIA/__init__.py` 1425 to 1442 and 2885
//! to 2891). The parent is the next control's up in the focus ancestry, walked
//! or held since an earlier commit, or an event's own read of it for a control
//! outside the ancestry.

use std::any::Any;

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State};
use verbatim_protocol::peer::batch::{Done, Missing, StepOutcome};
use verbatim_protocol::peer::walk_answers::{ReaderCrossingWalkEnd, ReaderPathAnswer};
use verbatim_protocol::peer::{AppFailure, EventKind, Failure, NodeApi};

use super::APP;
use super::events::states_now;
use super::inputs::{
    NodeRead, TIMED_OUT, answered, answers, control_of, finds, focuses, has, identified, walk,
};
use super::rig::{Did, Rig};
use crate::control_behaviours::behaviours::{self, ClassRead, Is};
use crate::features::{EnteredRead, ParentRead};
use crate::machinery::commands_and_events::event_data::{NameChange, On};
use crate::machinery::commands_and_events::events::Ended;
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::machinery::cx::Cx;
use crate::probe::EntryScript;
use crate::{Peer, Verdict};

fn text(text: &str) -> PropertyValue {
    PropertyValue::Text(text.to_owned())
}

/// Control `number`, of `role` with `states`, as a focus is read.
fn of(number: u64, role: Role, states: &[State]) -> NodeRead {
    let states = states.iter().copied().collect();
    let given = [
        has(PropertyId::Role, PropertyValue::Role(role)),
        has(PropertyId::States, PropertyValue::States(states)),
    ];
    identified(number, 1, control_of(number, given))
}

/// The list `number`, named "list", with the automation id `id` and a shortcut, as an
/// ancestor is read.
fn list(number: u64, id: &str) -> NodeRead {
    let given = [
        has(PropertyId::Name, text("list")),
        has(PropertyId::Role, PropertyValue::Role(Role::List)),
        has(PropertyId::ListShortcut, text("Alt+L")),
        has(PropertyId::AutomationId, text(id)),
        has(PropertyId::IsContent, PropertyValue::Flag(true)),
    ];
    identified(number, 1, answers::<EnteredRead>(given))
}

/// What the commit of a focus on `read`, control `number`, does, its walk
/// answered by `walked`.
fn gains(rig: &mut Rig, number: u64, read: NodeRead, walked: StepOutcome) -> Did {
    assert_eq!(focuses(rig, number, 1), ["ask Listener Read Ancestors"]);
    let steps = [StepOutcome::Done(Done::Read(read)), walked];
    let mut did = rig.answer(Peer::Listener, answered(steps));
    did.push(finds(rig, number, 1));
    did
}

/// A walk that took `ancestors`, up to `end`.
fn walked(ancestors: Vec<NodeRead>, end: ReaderCrossingWalkEnd) -> StepOutcome {
    StepOutcome::Done(walk(ancestors, end))
}

/// The focus on control 1, of `role` with `states`, in the list with the
/// automation id `id`, says `said`, after the list, and is the focus of the rig
/// returned.
#[track_caller]
fn first_in(id: &str, role: Role, states: &[State], said: &str) -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    let above = walked(vec![list(2, id)], ReaderCrossingWalkEnd::Exhausted);
    let did = gains(&mut rig, 1, of(1, role, states), above);
    assert_eq!(did, first_said(&[said]), "{id} {role:?} {states:?}");
    rig
}

/// What a first focus does, which enters the list, then says `said`.
fn first_said(said: &[&str]) -> Vec<String> {
    let mut did = vec!["ask 40 Read".to_owned()];
    did.extend(super::msaa::committed("list List Alt+ L"));
    did.extend(said.iter().map(|said| format!("say {said}")));
    did
}

/// In any case of its parent's id, a suggestion is a list item, whatever its
/// control type, with the states of one; below another parent it is what it
/// says it is.
#[test]
fn a_suggestion_is_a_list_item_by_its_parents_automation_id() {
    use State::{Checkable, Checked, Focusable, Focused, HalfPressed, Mixed, Pressed};
    for (role, states, own, as_item) in [
        (Role::Button, &[][..], "c1 Button", "c1"),
        (
            Role::ToggleButton,
            &[],
            "c1 ToggleButton not Pressed",
            "c1 not Checked",
        ),
        (
            Role::ToggleButton,
            &[Pressed],
            "c1 ToggleButton Pressed",
            "c1 Checked",
        ),
        (
            Role::ToggleButton,
            &[HalfPressed],
            "c1 ToggleButton HalfPressed",
            "c1 Mixed",
        ),
        (
            Role::CheckBox,
            &[],
            "c1 CheckBox not Checked",
            "c1 not Checked",
        ),
        (
            Role::CheckBox,
            &[Checked],
            "c1 CheckBox Checked",
            "c1 Checked",
        ),
        (Role::CheckBox, &[Mixed], "c1 CheckBox Mixed", "c1 Mixed"),
        (
            Role::RadioButton,
            &[Checkable, Focusable, Focused],
            "c1 RadioButton not Checked",
            "c1 not Selected",
        ),
        (
            Role::RadioButton,
            &[Checkable, Checked],
            "c1 RadioButton Checked",
            "c1",
        ),
    ] {
        first_in("Results", role, states, own);
        first_in("SuggestionsList", role, states, as_item);
        first_in("contextMenu", role, states, as_item);
    }
}

/// NVDA's `Dialog` is chosen before `SuggestionListItem` (1407 to 1417), so its
/// role wins, and an MSAA object has no such class.
#[test]
fn a_dialog_and_an_msaa_object_are_no_suggestions() {
    let kind = |api, role| {
        let read = ClassRead::of_role(api, Some(role)).under(Some("SuggestionsList"));
        behaviours::of(&read).has(Is::SuggestionItem)
    };
    assert!(kind(NodeApi::Uia, Role::Button));
    assert!(!kind(NodeApi::Uia, Role::Dialog));
    assert!(!kind(NodeApi::Msaa, Role::Button));
}

/// An entered ancestor that is a suggestion is a list item, which is not said,
/// where the list it says it is would be, with its shortcut.
#[test]
fn an_entered_suggestion_that_says_it_is_a_list_is_not_said() {
    for (id, said) in [
        ("Results", &["list List Alt+ L", "c1 Button"][..]),
        ("ContextMenu", &["c1 Button"]),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        let above = vec![list(2, ""), list(3, id)];
        let above = walked(above, ReaderCrossingWalkEnd::Exhausted);
        let did = gains(&mut rig, 1, of(1, Role::Button, &[]), above);
        assert_eq!(did, first_said(said), "{id}");
    }
}

/// A focus whose walk met the ancestry held at its own parent has that parent's
/// id from the entry held.
#[test]
fn a_suggestion_whose_parent_is_held_is_told_by_the_entry_held() {
    let mut rig = first_in("SuggestionsList", Role::Button, &[], "c1");
    let held = |place| walked(Vec::new(), ReaderCrossingWalkEnd::Before(place));
    for (number, place, said) in [(5, 1, "say c5"), (6, 0, "say c6 Button")] {
        let did = gains(&mut rig, number, of(number, Role::Button, &[]), held(place));
        let joined = [
            "ask 40 Read",
            "ask 40 Follow",
            "drop stale 2",
            said,
            "cancel 40 Withdrawn",
        ];
        assert_eq!(did, joined);
    }
}

/// A suggestion's told states are those of a list item too, since the tell has
/// its own role's.
#[test]
fn a_suggestions_told_states_are_a_list_items() {
    let mut rig = first_in("SuggestionsList", Role::ToggleButton, &[], "c1 not Checked");
    let watch = rig.last(APP);
    let told = states_now(&mut rig, watch, &[State::Pressed]);
    assert_eq!(told, ["say Checked"]);
}

/// An element that goes right after its cache is filled fails its walk alone:
/// its focus is committed and said by what the cache holds, as NVDA says one
/// whose parent it could not read (1427 to 1443). With no parent known it is no
/// suggestion.
#[test]
fn a_focus_whose_element_goes_after_its_read_is_said() {
    let failed = Failure::Call(AppFailure::Unreadable);
    for walked in [
        StepOutcome::NotThere(Missing::Object),
        StepOutcome::Failed(failed),
        StepOutcome::Failed(TIMED_OUT),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
        let read = Done::Read(of(1, Role::Button, &[]));
        let steps = [StepOutcome::Done(read), walked];
        let did = rig.answer(Peer::Listener, answered(steps));
        assert_eq!(did, ["ask 40 Read"]);
        let gone = || answered([StepOutcome::NotThere(Missing::Object)]);
        let committed = [
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1 Button",
        ];
        assert_eq!(rig.answer(APP, gone()), ["ask 40 Read"]);
        assert_eq!(rig.answer(APP, gone()), committed);
    }
}

/// An event's control outside the focus ancestry is judged by its parent's own
/// read, whose failure leaves the event's read as it is.
#[test]
fn an_events_control_outside_the_ancestry_is_judged_by_its_parents_read() {
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn raises(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        let On::Element(crate::EventObject::Element(element)) = on else {
            panic!("an element");
        };
        let element =
            crate::EventElement::new(element.token().clone(), element.identity().cloned());
        cx.raise::<NameChange>(On::Element(crate::EventObject::Element(element)));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_role(cx: &mut Cx, _: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<NameChange>().expect("a name change");
        cx.say(format!("{:?}", change.presented().role()));
        Ok(Verdict::Pass)
    }
    let parent = |id: &str| {
        let read = answers::<ParentRead>([has(PropertyId::AutomationId, text(id))]);
        let node = ReaderPathAnswer::Node(identified(2, 1, read));
        StepOutcome::Done(Done::PathFrom(node))
    };
    let missed = Done::PathFrom(ReaderPathAnswer::Missed { at: 0 });
    for (above, role) in [
        (parent("SuggestionsList"), "say Some(ListItem)"),
        (parent("Results"), "say Some(Button)"),
        (StepOutcome::Done(missed), "say Some(Button)"),
        (StepOutcome::Failed(TIMED_OUT), "say Some(Button)"),
        (StepOutcome::NotThere(Missing::Object), "say Some(Button)"),
    ] {
        let mut rig = super::events::rig(&[
            (|cx, on, data| Box::pin(raises(cx, on, data))) as EntryScript,
            |cx, on, data| Box::pin(says_role(cx, on, data)),
        ]);
        rig.tell_pumped(EventKind::UiaWindowOpened, 1).nothing();
        assert_eq!(rig.pass(PUMP_MAX_DELAY), ["ask Listener Read PathFrom"]);
        let read = Done::Read(of(1, Role::Button, &[]));
        let did: super::rig::Did =
            rig.answer(Peer::Listener, answered([StepOutcome::Done(read), above]));
        assert_eq!(did, [role]);
    }
}
