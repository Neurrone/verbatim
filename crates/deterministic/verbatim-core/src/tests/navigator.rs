//! The navigator: what it follows, and what its commands say.

use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State, StateSet};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{EventKind, Outcome, PropertyRead, fixtures};

use super::APP;
use super::behaviours::commits_ancestry;
use super::caret::{classic_edit, edit_field};
use super::drain::carets::caret_drained;
use super::drain::{accepts, reads, win};
use super::events::property_now;
use super::inputs::{
    FOCUS_TEXT, NodeRead, TIMED_OUT, addressed, answered, committed_read, control_of, first, gains,
    has, identified, joined, refinds, text_read, walk, with_text_read,
};
use super::msaa::items::{focused_as, item};
use super::msaa::{WINDOW, answers, candidate, client, drawn, msaa_focus, object};
use super::rig::{Did, Rig};
use super::rules::around::path;
use super::synth_settings_ring::run_mapped;
use crate::features::review::navigator::Script::{
    self, Current, FirstChild, Next, Parent, Previous, ToFocus, ToggleFocusMovesNavigator,
};
use crate::features::{
    CommandName, ControlRead, FocusedRead, ParentRead, SelectionRead, StatesRead,
};
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::sim::{classed, of_an_event};

/// Whether the navigator is on the focus's own entry.
fn on_focus(rig: &Rig) -> bool {
    rig.reducer.core().navigator_is_focus()
}

/// The request of a move from an object, and from an element, whose kind may depend on
/// its parent.
const MOVE: &str = "ask 40 PathFrom";
const ELEMENT_MOVE: &str = "ask 40 PathFrom PathFrom";

/// The answer of a move to `there`, a control as a focus is read.
fn found(there: Option<NodeRead>) -> StepOutcome {
    path(there.map(|mut read| {
        of_an_event(&mut read);
        read
    }))
}

/// The command of `script` moves from an object to `there`, or finds none there.
#[track_caller]
fn moves(rig: &mut Rig, script: Script, there: Option<NodeRead>) -> Did {
    assert_eq!(run(rig, script), [MOVE]);
    rig.answer(APP, answered([found(there)]))
}

/// The same from an element, to one whose parent has nothing read.
#[track_caller]
fn moves_element(rig: &mut Rig, script: Script, there: Option<NodeRead>) -> Did {
    assert_eq!(run(rig, script), [ELEMENT_MOVE]);
    rig.answer(APP, answered([found(there), found(None)]))
}

/// The navigator leaves the focus of [`first`] for its parent, element 2.
#[track_caller]
pub(super) fn leaves(rig: &mut Rig) {
    let parent = identified(2, 1, control_of(2, []));
    assert_eq!(moves_element(rig, Parent, Some(parent)), ["say c2"]);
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
    moves(&mut rig, Parent, Some(object(22, client(7), false))).said();
    assert!(!on_focus(&rig));
    rig
}

/// The command that has the navigator follow the focus, or not, is pressed, which makes it
/// `on`.
#[track_caller]
fn toggles_following(rig: &mut Rig, on: bool) {
    let says = if on {
        "say FocusMovesNavigatorOn"
    } else {
        "say FocusMovesNavigatorOff"
    };
    assert_eq!(run(rig, ToggleFocusMovesNavigator), ["save", says]);
    let saved = rig.saved.last().expect("a save");
    assert_eq!(saved.per_profile.reader.follow_focus, on);
}

/// NVDA makes the later object of a repeat its focus, though it says nothing of it, and
/// the navigator goes there where it follows the focus.
#[test]
fn the_navigator_goes_back_to_a_focus_read_again_as_it_was_if_it_follows() {
    for follows in [true, false] {
        let mut rig = left_for_above(client(3), item(20));
        if !follows {
            toggles_following(&mut rig, false);
        }
        assert_eq!(focused_as(&mut rig, 23, item(23)), [""; 0]);
        assert_eq!(rig.decided(), ["repeat"]);
        assert_eq!(on_focus(&rig), follows);
    }
}

/// `script_toggleFocusMovesNavigatorObject` (`globalCommands.py` 3408 to 3418). Off from
/// the start there is no navigator object until the command that goes to the focus. It then
/// stays on that control, which can be read and moved from, until it follows again
/// (`api.py` 189 to 190).
#[test]
fn a_navigator_that_does_not_follow_the_focus_stays_on_its_control() {
    let mut rig = Rig::listening_with(&[APP]);
    toggles_following(&mut rig, false);
    first(&mut rig);
    for script in [Current, Parent, Next, Previous, FirstChild] {
        assert_eq!(run(&mut rig, script), NONE, "{script:?}");
    }
    assert_eq!(run(&mut rig, ToFocus), ["say MoveToFocus", READ]);
    assert!(on_focus(&rig));
    answers_read(&mut rig, 1, control("c1", Role::Button, &[])).said();
    let object = rig.read(|core| core.navigator_object());
    assert!(object.is_some());
    for number in [4, 5] {
        let met = (&[][..], ReaderCrossingWalkEnd::Before(1));
        gains(&mut rig, number, met, number).said();
        assert!(!on_focus(&rig));
        assert_eq!(rig.read(|core| core.navigator_object()), object);
    }
    assert_eq!(run(&mut rig, Current), [READ]);
    let now = control("c1 now", Role::Button, &[]);
    assert_eq!(answers_read(&mut rig, 1, now), ["say c1 now Button"]);
    leaves(&mut rig);
    toggles_following(&mut rig, true);
    assert!(!on_focus(&rig));
    let met = (&[][..], ReaderCrossingWalkEnd::Before(1));
    gains(&mut rig, 6, met, 6).said();
    assert!(on_focus(&rig));
}

/// One refused as it arrives becomes no focus (`IAccessibleHandler/__init__.py` 863 to
/// 872), and moves nothing.
#[test]
fn the_navigator_stays_where_it_is_at_a_focus_event_refused() {
    let focus = client(0);
    let mut rig = left_for_above(focus, object(20, focus, true));
    assert_eq!(msaa_focus(&mut rig, focus, "Edit"), ["ask 40 Read"]);
    let again = vec![Done::Read(candidate(23, focus, true))];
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

/// Every command.
const ALL: [Script; 6] = [Current, ToFocus, Parent, Next, Previous, FirstChild];

const NONE: [&str; 1] = ["say NoNavigatorObject"];

/// With no focus yet, and once the navigator's reader ended.
#[test]
fn with_no_navigator_object_each_command_says_so() {
    let mut rig = Rig::listening_with(&[APP]);
    for script in ALL {
        assert_eq!(run(&mut rig, script), NONE, "{script:?}");
    }
    first(&mut rig);
    rig.outpost_ends(APP).nothing();
    for script in ALL {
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

/// A move back onto the focus comes to another object that is the focus by NVDA's `==`, so
/// what it said is dropped with the focus's own (`eventHandler.py` 208 to 218).
#[test]
fn a_later_focus_drops_what_a_move_back_onto_the_last_said() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    leaves(&mut rig);
    let focus = identified(1, 1, control_of(1, []));
    assert_eq!(moves_element(&mut rig, FirstChild, Some(focus)), ["say c1"]);
    assert!(!on_focus(&rig));
    let met = (&[][..], ReaderCrossingWalkEnd::Before(1));
    assert_eq!(gains(&mut rig, 4, met, 4), joined(&[1, 3], "c4"));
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

/// The MSAA object `ids`, kept as node `number`, a group of `states`.
fn group(number: u64, ids: MsaaIds, states: &[State]) -> NodeRead {
    let read = super::inputs::answers::<FocusedRead>(control("Group", Role::Group, states));
    addressed(fixtures::node_read(number, WINDOW, read), ids)
}

/// Commits the MSAA item 20, whose walk reads group 21 above it, unless `held` has it.
#[track_caller]
fn in_group() -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(msaa_focus(&mut rig, client(3), "Edit"), ["ask 40 Read"]);
    drawn(&mut rig, 20, client(3));
    let above = vec![group(21, client(7), &[State::Expanded])];
    let above = walk(above, ReaderCrossingWalkEnd::Exhausted);
    answers(&mut rig, vec![committed_read(item(20)), above]).said();
    rig
}

/// Each relation is asked for, and what it gives is said as a focus is
/// (`globalCommands.py` 1758, 1789, 1818 and 1849). At an edge, where the step failed, and
/// where the program or its reader ended, the navigator stays, and the message is the
/// command's own (1748, 1779, 1808 and 1839). Where the program does not respond it stays
/// too, and that is indicated in place of the message (`docs/parity/review.md`, "Navigator
/// moves in an application that stops answering").
#[test]
fn a_move_says_the_object_there_or_that_there_is_none() {
    for (script, relation, edge) in [
        (Parent, "Parent", "say NoContainingObject"),
        (Next, "Next", "say NoNextObject"),
        (Previous, "Previous", "say NoPreviousObject"),
        (FirstChild, "FirstChild", "say NoObjectsInside"),
    ] {
        let mut rig = in_group();
        let failed = verbatim_protocol::peer::Failure::NoUnit;
        for (none, did) in [
            (answered([path(None)]), edge),
            (answered([StepOutcome::Failed(failed)]), edge),
            (Outcome::NotThere, edge),
            (Outcome::Ended, edge),
            (
                answered([StepOutcome::Failed(TIMED_OUT)]),
                "play AppNotResponding",
            ),
            (Outcome::NotResponding, "play AppNotResponding"),
        ] {
            assert_eq!(run(&mut rig, script), [MOVE]);
            let asked = rig.read.take().expect("a path");
            assert!(asked.contains(&format!("Move({relation})")), "{asked}");
            assert_eq!(rig.answer(APP, none), [did]);
            assert!(on_focus(&rig));
        }
        let states = [State::Focusable, State::Selectable];
        let read = super::inputs::answers::<ControlRead>(control("A", Role::ListItem, &states));
        let there = addressed(fixtures::node_read(30, WINDOW, read), client(4));
        let said = ["say A not Selected"];
        assert_eq!(moves(&mut rig, script, Some(there)), said, "{script:?}");
        assert!(!on_focus(&rig));
        assert_eq!(run(&mut rig, Current), [READ]);
    }
}

/// A dialog's text is read for its description before the navigator goes to it, so a program
/// that does not respond then is indicated too, and the navigator stays.
#[test]
fn a_move_to_a_dialog_whose_text_is_not_answered_stays() {
    let mut rig = in_group();
    let read = super::inputs::answers::<ControlRead>(control("Ask", Role::Dialog, &[]));
    let dialog = addressed(fixtures::node_read(30, WINDOW, read), client(4));
    assert_eq!(moves(&mut rig, Parent, Some(dialog)), ["ask 40 Subtree"]);
    let did = rig.answer(APP, Outcome::NotResponding);
    assert_eq!(did, ["play AppNotResponding"]);
    assert!(on_focus(&rig));
}

/// What a change of the states of group 7 says, which are `Expanded` and `Checked` now:
/// the whole of them, where nothing was said of them, and nothing where an object that is
/// no ancestor has its event ids (`IAccessibleHandler/__init__.py` 690 to 720,
/// `NVDAObjects/__init__.py` 1341 to 1356).
#[track_caller]
fn group_checked(rig: &mut Rig) -> Vec<String> {
    (rig.heard(win(EventKind::StateChange, client(7)))).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[WINDOW])]);
    let did = accepts(rig, &[WINDOW]);
    if did.all().is_empty() {
        return Vec::new();
    }
    let states = [State::Expanded, State::Checked].into_iter().collect();
    let values = super::inputs::answers::<StatesRead>([
        has(PropertyId::Role, PropertyValue::Role(Role::Group)),
        has(PropertyId::States, PropertyValue::States(states)),
    ]);
    let read = addressed(fixtures::node_read(21, WINDOW, values), client(7));
    answers(rig, vec![Done::Read(read)]).all()
}

/// The parent that the focus's own walk read is that very ancestor, as NVDA stores it
/// (`api.py` 145 and 146), so a change of it is told against what the move said. Any other
/// object of its event ids takes them, and nothing is said of it.
#[test]
fn a_change_of_an_ancestor_is_told_against_what_a_move_to_it_said() {
    let group = |number| Some(group(number, client(7), &[State::Expanded]));
    // The walk read it, and it was announced as the focus entered it.
    let mut rig = in_group();
    moves(&mut rig, Parent, group(22)).said();
    assert_eq!(group_checked(&mut rig), ["say Checked"]);
    // The next object of the parent, then the parent again, which is another object.
    let mut rig = in_group();
    moves(&mut rig, Parent, group(22)).said();
    moves(&mut rig, Next, Some(object(30, client(4), false))).said();
    moves(&mut rig, Previous, group(23)).said();
    assert_eq!(group_checked(&mut rig), [""; 0]);
    // A later focus repeats the one below, and has read no parent.
    let mut rig = in_group();
    assert_eq!(focused_as(&mut rig, 24, item(24)), [""; 0]);
    assert_eq!(rig.decided(), ["repeat"]);
    moves(&mut rig, Parent, group(22)).said();
    assert_eq!(group_checked(&mut rig), [""; 0]);
}

/// A group box is entered by the walk, by `container`, and is not the parent
/// (`NVDAObjects/IAccessible/__init__.py` 2325 to 2341): what the move says is kept of the
/// parent, and of the group nothing but its announcement.
#[test]
fn a_parent_that_is_not_the_ancestor_above_is_an_object_of_its_own() {
    let mut rig = in_group();
    let window = group(25, client(8), &[State::Checked]);
    moves(&mut rig, Parent, Some(window)).said();
    let of = |rig: &Rig, place: usize| {
        rig.reducer.core().focus().ancestry_fields()[place]
            .reported
            .clone()
    };
    let before = of(&rig, 1);
    assert_eq!(run(&mut rig, Current), [READ]);
    answers_read(&mut rig, 25, control("Other", Role::Pane, &[])).said();
    assert_eq!(of(&rig, 1), before);
    assert!(!before.contains("Checked"), "{before}");
}

/// An ancestor that the listener read has no node until a move to it, whose own read gives
/// one: it can then be asked, and moved from, until its reader ends.
#[test]
fn a_move_to_an_ancestor_the_listener_read_gives_it_a_node() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(rig.read(|core| core.focus().kept_ids()), [None, None]);
    leaves(&mut rig);
    let kept = rig.read(|core| core.focus().kept_ids());
    assert!(matches!(kept[..], [Some(_), None]), "{kept:?}");
    assert_eq!(run(&mut rig, Current), [READ]);
    answers_read(&mut rig, 2, control("c2", Role::Pane, &[])).said();
    assert_eq!(
        moves_element(&mut rig, Parent, None),
        ["say NoContainingObject"]
    );
    rig.outpost_ends(APP).nothing();
    assert_eq!(run(&mut rig, Parent), NONE);
}

/// An item of a list of suggestions is one by its parent's automation id
/// (`NVDAObjects/UIA/__init__.py` 1425 to 1442), which is read in the move's own request.
#[test]
fn an_element_moved_to_is_of_a_kind_by_its_parent() {
    for (id, said) in [("SuggestionsList", "say B"), ("Other", "say B Button")] {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        assert_eq!(run(&mut rig, Next), [ELEMENT_MOVE]);
        let id = has(PropertyId::AutomationId, PropertyValue::Text(id.to_owned()));
        let parent = identified(6, 1, super::inputs::answers::<ParentRead>([id]));
        let button = control("B", Role::Button, &[]);
        let button = identified(5, 1, super::inputs::answers::<ControlRead>(button));
        let steps = answered([path(Some(button)), path(Some(parent))]);
        assert_eq!(rig.answer(APP, steps), [said]);
    }
}
