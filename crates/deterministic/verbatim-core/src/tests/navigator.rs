//! The navigator: what it follows, and what its commands say.

use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State, StateSet};
use verbatim_protocol::peer::PropertyRead;
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use super::APP;
use super::behaviours::commits_ancestry;
use super::caret::{classic_edit, edit_field};
use super::drain::carets::caret_drained;
use super::events::property_now;
use super::inputs::{
    FOCUS_TEXT, NodeRead, answered, committed_read, first, gains, has, identified, joined, refinds,
    text_read, walk, with_text_read,
};
use super::msaa::items::{focused_as, item};
use super::msaa::{answers, candidate, client, drawn, msaa_focus, object};
use super::rig::{Did, Rig};
use super::synth_settings_ring::run_mapped;
use crate::Core;
use crate::features::review::navigator::Script::{self, Current, ToFocus};
use crate::features::{CommandName, ControlRead, SelectionRead};
use crate::sim::classed;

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

/// The command of `script` is pressed.
#[track_caller]
fn run(rig: &mut Rig, script: Script) -> Did {
    run_mapped(rig, CommandName::Navigator(script))
}

/// The read of a control that a command says.
const READ: &str = "ask 40 Read";

/// What a control of `role` and `states` named `name` answers.
fn control(name: &str, role: Role, states: &[State]) -> Vec<PropertyRead> {
    let states: StateSet = states.iter().copied().collect();
    vec![
        has(PropertyId::Name, PropertyValue::Text(name.to_owned())),
        has(PropertyId::Role, PropertyValue::Role(role)),
        has(PropertyId::States, PropertyValue::States(states)),
    ]
}

/// The application answers the read of control `number` with `read`.
#[track_caller]
fn answers_read(rig: &mut Rig, number: u64, read: Vec<PropertyRead>) -> Did {
    let read = super::inputs::answers::<ControlRead>(read);
    let read = StepOutcome::Done(Done::Read(identified(number, 1, read)));
    rig.answer(APP, answered([read]))
}

const NONE: [&str; 1] = ["say NoNavigatorObject"];

/// With no focus yet, and once the navigator's reader ended.
#[test]
fn with_no_navigator_object_each_command_says_so() {
    let mut rig = Rig::listening_with(&[APP]);
    for script in [Current, ToFocus] {
        assert_eq!(run(&mut rig, script), NONE, "{script:?}");
    }
    first(&mut rig);
    rig.outpost_ends(APP).nothing();
    for script in [Current, ToFocus] {
        assert_eq!(run(&mut rig, script), NONE, "{script:?}");
    }
}

/// A focused button, as it is now, for a query (`globalCommands.py` 1567), and an object
/// above it, which has left the focus.
#[test]
fn the_current_object_is_read_and_said_as_asked_for() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(run(&mut rig, Current), [READ]);
    let states = [State::Focused, State::Focusable];
    let mut button = control("Reset", Role::Button, &states);
    let shortcut = PropertyValue::Text("Alt+r".to_owned());
    button.push(has(PropertyId::KeyboardShortcut, shortcut));
    let said = ["say Reset Button Focused Alt+ r"];
    assert_eq!(answers_read(&mut rig, 1, button), said);
    let mut rig = left_for_above(client(3), item(20));
    assert_eq!(run(&mut rig, Current), [READ]);
    let pane = control("Above", Role::Pane, &[]);
    assert_eq!(answers_read(&mut rig, 21, pane), ["say Above Pane"]);
}

/// `script_navigatorObject_toFocus` (1668 to 1683): the message, then the focus as it is
/// now, as a focus.
#[test]
fn to_focus_moves_there_and_says_the_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    leaves(&mut rig);
    assert_eq!(run(&mut rig, ToFocus), ["say MoveToFocus", READ]);
    assert!(on_focus(&rig));
    let item = control("alpha", Role::ListItem, &[State::Focused]);
    assert_eq!(answers_read(&mut rig, 1, item), ["say alpha"]);
}

/// What is said for the reason of a focus is dropped once that is left (`eventHandler.py`
/// 208 to 218), and what was asked for is not (297 to 298).
#[test]
fn a_later_focus_drops_what_to_focus_said_of_the_last_and_no_query() {
    for (script, asks, stale) in [
        (Current, &[READ][..], &[1][..]),
        (ToFocus, &["say MoveToFocus", READ], &[1, 3]),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        assert_eq!(run(&mut rig, script), asks);
        answers_read(&mut rig, 1, control("c1", Role::Button, &[])).said();
        let met = (&[][..], ReaderCrossingWalkEnd::Before(1));
        assert_eq!(gains(&mut rig, 4, met, 4), joined(stale, "c4"));
    }
}

/// The only one selected of its container is not said to be (`speech/speech.py` 797 to
/// 816), but where that is asked for.
#[test]
fn to_focus_says_no_selected_of_the_only_one_that_is() {
    let states = [State::Selectable, State::Focusable, State::Selected];
    let tab = || control("c1", Role::Tab, &states);
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    for (count, said) in [(1, "say c1 Tab"), (2, "say c1 Tab Selected")] {
        assert_eq!(run(&mut rig, ToFocus), ["say MoveToFocus", READ]);
        assert_eq!(answers_read(&mut rig, 1, tab()), [READ]);
        let count = has(PropertyId::SelectedInContainer, PropertyValue::Count(count));
        let count = super::inputs::answers::<SelectionRead>([count]);
        let count = StepOutcome::Done(Done::Read(identified(1, 1, count)));
        assert_eq!(rig.answer(APP, answered([count])), [said]);
    }
    assert_eq!(run(&mut rig, Current), [READ]);
    assert_eq!(answers_read(&mut rig, 1, tab()), ["say c1 Tab Selected"]);
}

/// An edit field's text is said in place of its value (`speech/speech.py` 905 to 923).
#[test]
fn both_say_the_text_of_an_edit_field() {
    for (script, asks, said) in [
        (Current, &[READ][..], "say Text Document Focused alpha"),
        (
            ToFocus,
            &["say MoveToFocus", READ],
            "say Text Document alpha",
        ),
    ] {
        let mut rig = edit_field();
        assert_eq!(run(&mut rig, script), asks);
        let mut read = control("Text", Role::Document, &[State::Focused]);
        read.push(has(
            PropertyId::Value,
            PropertyValue::Text("all".to_owned()),
        ));
        assert_eq!(answers_read(&mut rig, 1, read), [FOCUS_TEXT]);
        assert_eq!(text_read(&mut rig, "alpha"), [said]);
    }
}

/// A change of the selection is told from a focus's announcement on
/// (`event_gainFocus`, `NVDAObjects/behaviors.py` 338 to 340), not from a command's.
#[test]
fn a_command_does_not_begin_to_tell_the_selection() {
    let mut rig = classic_edit(false);
    rig.reducer.change_ahead(|core| {
        let node = core.focus().node().expect("a focus");
        core.unannounced(&node);
    });
    assert_eq!(run(&mut rig, ToFocus), ["say MoveToFocus", READ]);
    let read = control("Text", Role::EditableText, &[State::Focused]);
    let did = answers_read(&mut rig, 20, read);
    let did = with_text_read(&mut rig, did, "alpha");
    assert_eq!(did, ["say Text EditableText alpha"]);
    caret_drained(&mut rig).nothing();
}

/// What a command said is what a change is told against (`speech/speech.py` 770 to 786).
#[test]
fn a_change_to_what_a_command_said_says_nothing() {
    for (now, said) in [("new", &[][..]), ("newer", &["say newer"])] {
        let button = classed(1, Role::Button, "Button", None);
        let (mut rig, watch) = commits_ancestry(button, Vec::new(), "c1 Button");
        assert_eq!(run(&mut rig, Current), [READ]);
        answers_read(&mut rig, 1, control("new", Role::Button, &[])).said();
        let name = PropertyValue::Text(now.to_owned());
        assert_eq!(property_now(&mut rig, watch, PropertyId::Name, name), said);
    }
}

/// A focus that reads as the committed one did then is the same, though a command read and
/// said it otherwise since (`IAccessibleHandler/__init__.py` 863 to 872).
#[test]
fn what_a_command_reads_is_not_what_a_repeat_is_compared_with() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focused_as(&mut rig, 20, item(20)).len(), 1);
    assert_eq!(run(&mut rig, Current), [READ]);
    answers_read(&mut rig, 20, control("Other", Role::ListItem, &[])).said();
    assert_eq!(focused_as(&mut rig, 22, item(22)), [""; 0]);
    assert_eq!(rig.decided(), ["repeat"]);
}
