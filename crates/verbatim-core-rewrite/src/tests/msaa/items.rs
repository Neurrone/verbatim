//! A list item whose focus is told twice, as its list and itself both raise
//! one, or as the read after a menu finds it beside its own: said once while
//! nothing came between, and said again after anything that did
//! (`docs/parity/focus-events.md`, "Duplicate focus suppression").

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{AppFailure, EventKind, Failure, Outcome};

use super::{
    MSAA_READ, answers, candidate, client, drawn, msaa_focus, msaa_tell, object, provider, unread,
};
use crate::Input;
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::tests::APP;
use crate::tests::drain::{accepts, holding, reads, win};
use crate::tests::inputs::{self, NodeRead, activated, addressed, committed_read, has, says, walk};
use crate::tests::keys::press;
use crate::tests::rig::{Did, Rig};
use crate::tests::startup::{FAKE, READS, answered, menu_ends, program};

/// The item of the list, the third of five, by its ids.
const ITEM: i32 = 3;

/// The item's read as a focus, node `number`: selected, with no value.
pub(in crate::tests) fn item(number: u64) -> NodeRead {
    let read = object(number, client(ITEM), true);
    let states = [State::Focused, State::Selected].into_iter().collect();
    [
        (PropertyId::Name, PropertyValue::Text("Bin".to_owned())),
        (PropertyId::Role, PropertyValue::Role(Role::ListItem)),
        (PropertyId::States, PropertyValue::States(states)),
        (PropertyId::PositionInSet, PropertyValue::Count(3)),
        (PropertyId::SetSize, PropertyValue::Count(5)),
    ]
    .into_iter()
    .fold(read, |read, (id, value)| with(read, id, Ok(Some(value))))
}

/// `read` with `value` as what `id` answered.
fn with(
    mut read: NodeRead,
    id: PropertyId,
    value: Result<Option<PropertyValue>, AppFailure>,
) -> NodeRead {
    let mut answers = read.values.0.iter_mut();
    let answer = answers.find(|answer| answer.id == id);
    answer.expect("a property the focus's read asks").value = value;
    read
}

/// The application answers the read of a focus with `read` and no ancestors:
/// what Core did.
#[track_caller]
pub(in crate::tests) fn answers_focus(rig: &mut Rig, read: NodeRead) -> Did {
    let none = walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    answers(rig, vec![committed_read(read), none])
}

/// A focus on the item told, tried and at its turn read as `read`, node
/// `number`: what Core said.
#[track_caller]
fn focused_as(rig: &mut Rig, number: u64, read: NodeRead) -> Vec<String> {
    let ids = client(ITEM);
    assert_eq!(msaa_focus(rig, ids, "Edit"), ["ask 40 Read"]);
    drawn(rig, number, ids);
    answers_focus(rig, read).said()
}

/// What the item says.
const SAID: [&str; 1] = ["say Bin Selected 3 of 5"];

/// Core with the item said.
fn on_item() -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focused_as(&mut rig, 20, item(20)), SAID);
    rig
}

/// Another focus on the item, which reads as it did, says nothing.
#[track_caller]
fn unsaid_again(rig: &mut Rig, number: u64) {
    assert_eq!(focused_as(rig, number, item(number)), [""; 0]);
    assert_eq!(rig.decided(), ["repeat"]);
}

/// Another focus on the item, which reads as it did, says it again.
#[track_caller]
fn said_again(rig: &mut Rig) {
    assert_eq!(focused_as(rig, 29, item(29)), SAID);
}

#[test]
fn an_item_focused_again_with_nothing_between_is_said_once() {
    let mut rig = on_item();
    unsaid_again(&mut rig, 21);
    unsaid_again(&mut rig, 22);
    assert!(rig.idle());
}

/// The list's focus, which finds its item, and the item's own, in one drain but
/// in a run each, so both join before the first is committed.
#[test]
fn an_items_two_focuses_queued_together_are_said_once() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    let between = win(EventKind::StateChange, client(5));
    rig.heard(win(EventKind::MsaaFocus, client(0))).nothing();
    rig.heard(between).nothing();
    rig.heard(win(EventKind::MsaaFocus, client(ITEM))).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), ["ask 40 Read"]);
    let tried = vec![Done::Read(candidate(20, client(ITEM), true))];
    assert_eq!(answers(&mut rig, tried), [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), ["ask 40 Read"]);
    drawn(&mut rig, 21, client(ITEM));
    let did = answers_focus(&mut rig, item(20));
    assert_eq!(did.lines.last().map(String::as_str), Some(MSAA_READ));
    assert_eq!(did.said(), SAID);
    answers_focus(&mut rig, item(21)).nothing();
    assert_eq!(rig.decided(), ["repeat"]);
}

/// Each of what tells one item from the next, changed, or not read the second
/// time or the first: said.
#[test]
fn an_item_that_reads_otherwise_or_was_not_read_is_said_again() {
    let states = [State::Focused].into_iter().collect();
    let changed = [
        (PropertyId::States, PropertyValue::States(states)),
        (PropertyId::Role, PropertyValue::Role(Role::TreeItem)),
        (PropertyId::PositionInSet, PropertyValue::Count(2)),
        (PropertyId::SetSize, PropertyValue::Count(4)),
        (PropertyId::Name, PropertyValue::Text("Box".to_owned())),
        (PropertyId::Value, PropertyValue::Text("full".to_owned())),
    ];
    let failed = Err(AppFailure::TimedOut);
    for (id, value) in changed {
        let mut rig = on_item();
        let now = with(item(21), id, Ok(Some(value)));
        assert_ne!(focused_as(&mut rig, 21, now), [""; 0], "{id:?}");
        let mut rig = on_item();
        let now = with(item(21), id, failed.clone());
        assert_ne!(focused_as(&mut rig, 21, now), [""; 0], "{id:?} fails");
        let mut rig = Rig::listening_with(&[APP]);
        for number in [20, 21] {
            let now = with(item(number), id, failed.clone());
            let said = focused_as(&mut rig, number, now);
            assert_ne!(said, [""; 0], "{id:?} fails twice");
        }
    }
}

#[test]
fn an_item_focused_again_after_a_key_is_said_again() {
    let mut rig = on_item();
    assert_eq!(press(&mut rig, 1, says("key")).said(), ["say key"]);
    said_again(&mut rig);
}

/// The return to an item after another control, which an MSAA or a UI
/// Automation focus committed.
#[test]
fn an_item_focused_again_after_another_control_is_said_again() {
    let mut rig = on_item();
    let other = super::repeats::takes(&mut rig, client(4), 21);
    assert_eq!(other.said(), ["say c21"]);
    said_again(&mut rig);
}

/// A click elsewhere whose object's read failed, or found no focus, may have
/// taken the user there, so the return to the item is said (ADR 0004,
/// 2026-11-18).
#[test]
fn an_item_focused_again_after_a_failed_try_is_said_again() {
    let mut rig = on_item();
    assert_eq!(msaa_focus(&mut rig, client(4), "Edit"), ["ask 40 Read"]);
    rig.answer(APP, Outcome::NotThere).nothing();
    assert_eq!(rig.decided(), ["refused Unread(Unanswered(NotThere))"]);
    said_again(&mut rig);

    let mut rig = on_item();
    assert_eq!(msaa_focus(&mut rig, client(4), "Edit"), ["ask 40 Read"]);
    let unfocused = vec![Done::Read(candidate(21, client(4), false))];
    assert_eq!(answers(&mut rig, unfocused), ["ask 40 Ancestors"]);
    let above = walk(vec![unread(5)], ReaderCrossingWalkEnd::Exhausted);
    answers(&mut rig, vec![above]).nothing();
    assert_eq!(rig.decided(), ["refused NotFocused"]);
    said_again(&mut rig);
}

/// A focus refused before its object is asked for says nothing of where the
/// user went: a UI Automation window's.
#[test]
fn an_item_focused_again_after_a_focus_refused_unasked_is_said_once() {
    let mut rig = on_item();
    let window = "Windows.UI.Core.CoreWindow";
    assert_eq!(msaa_focus(&mut rig, client(4), window), ["ask 40 Read"]);
    let began = rig.now.0;
    provider(&mut rig, true, began).nothing();
    assert_eq!(rig.decided(), ["refused UiaWindow"]);
    unsaid_again(&mut rig, 21);
}

/// The first focus's own read failed, so nothing was said of it.
#[test]
fn an_item_whose_first_focus_gave_up_is_said() {
    let mut rig = Rig::listening_with(&[APP]);
    let ids = client(ITEM);
    assert_eq!(msaa_focus(&mut rig, ids, "Edit"), ["ask 40 Read"]);
    drawn(&mut rig, 20, ids);
    rig.answer(APP, Outcome::NotThere).nothing();
    let gave_up = "gave up focus after waiting: GaveUp(Unanswered(NotThere))";
    assert_eq!(rig.decided(), [gave_up]);
    said_again(&mut rig);
}

/// The item's states once it is checked.
const CHECKED: [State; 3] = [State::Focused, State::Selected, State::Checked];

/// The item's change of states, told, its read answered as `now`: what Core
/// said.
#[track_caller]
fn states_told(rig: &mut Rig, now: &[State]) -> Vec<String> {
    rig.heard(win(EventKind::StateChange, client(ITEM)))
        .nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
    assert_eq!(accepts(rig, &[9]), ["ask 40 Read"]);
    let role = has(PropertyId::Role, PropertyValue::Role(Role::ListItem));
    let states = PropertyValue::States(now.iter().copied().collect());
    let values =
        inputs::answers::<crate::features::StatesRead>([role, has(PropertyId::States, states)]);
    let read = verbatim_protocol::peer::fixtures::node_read(20, 9, values);
    let read = addressed(read, client(ITEM));
    answers(rig, vec![Done::Read(read)]).said()
}

/// The second focus is compared with what the item was last read as, a change
/// told since among it.
#[test]
fn an_item_focused_again_after_its_change_is_told_says_the_change_alone() {
    let mut rig = on_item();
    assert_eq!(states_told(&mut rig, &CHECKED), ["say Checked"]);
    let states = PropertyValue::States(CHECKED.into_iter().collect());
    let now = with(item(21), PropertyId::States, Ok(Some(states)));
    assert_eq!(focused_as(&mut rig, 21, now), [""; 0]);
    assert_eq!(rig.decided(), ["repeat"]);
}

/// Its change told behind the second focus, which already reads it: the item
/// again, as NVDA says it.
#[test]
fn an_item_focused_again_before_its_change_is_told_is_said_with_the_change() {
    let mut rig = on_item();
    let states = PropertyValue::States(CHECKED.into_iter().collect());
    let now = with(item(21), PropertyId::States, Ok(Some(states)));
    let said = focused_as(&mut rig, 21, now);
    assert_eq!(said, ["say Bin Selected Checked 3 of 5"]);
}

/// The read after a menu finds the item, node `number`, which is then read as
/// the focus: what Core said.
#[track_caller]
fn found_after_a_menu(rig: &mut Rig, number: u64) -> Vec<String> {
    assert_eq!(rig.pass(FAKE), [READS]);
    assert_eq!(answered(rig, program("Edit")), ["ask 40 Read"]);
    drawn(rig, number, client(ITEM));
    answers_focus(rig, item(number)).said()
}

/// A menu's command opens a dialog on its list: the read after the menu and
/// the list's own focus both find the item.
#[test]
fn an_item_found_after_a_menu_and_told_is_said_once() {
    let mut rig = Rig::listening_with(&[APP]);
    let behind = super::repeats::takes(&mut rig, client(0), 19);
    assert_eq!(behind.said(), ["say c19"]);
    menu_ends(&mut rig);
    assert_eq!(found_after_a_menu(&mut rig, 20), SAID);
    unsaid_again(&mut rig, 21);

    let mut rig = on_item();
    menu_ends(&mut rig);
    assert_eq!(found_after_a_menu(&mut rig, 21), [""; 0]);
    assert_eq!(rig.decided(), ["repeat"]);
}

/// The read after a menu that finds nothing leaves the item to be said again.
#[test]
fn an_item_focused_again_after_a_menus_failed_read_is_said_again() {
    let mut rig = on_item();
    menu_ends(&mut rig);
    assert_eq!(rig.pass(FAKE), [READS]);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    rig.answer(APP, Outcome::NotThere).nothing();
    rig.decided();
    said_again(&mut rig);
}

/// The unsaid focus is where the focus is, so the read a menu's end asked for
/// is needless, as after a commit of the same control.
#[test]
fn an_unsaid_focus_drops_the_waiting_read_after_a_menu() {
    let mut rig = on_item();
    menu_ends(&mut rig);
    unsaid_again(&mut rig, 21);
    rig.pass(FAKE).nothing();
}

/// A focus that joins in the drain of a key's own effect repeats nothing said
/// before the key, though the item's first focus was raised before it: that
/// one joined after the key, whose cut does not reach it.
#[test]
fn an_item_whose_first_focus_joined_after_a_key_is_said_once_after_it() {
    let mut rig = Rig::listening_with(&[APP]);
    let ids = client(ITEM);
    assert_eq!(msaa_tell(&mut rig, ids), [reads(&[9])]);
    press(&mut rig, 1, says("key")).nothing();
    assert_eq!(accepts(&mut rig, &[9]), ["ask 40 Read"]);
    let tried = vec![Done::Read(candidate(20, ids, true))];
    let did = answers(&mut rig, tried);
    assert_eq!(did, ["say key", "keys held 1", MSAA_READ]);
    assert_eq!(answers_focus(&mut rig, item(20)).said(), SAID);
    unsaid_again(&mut rig, 21);
}

/// The first focus's job ran out of its time, so nothing was said of it, though
/// the control that stays committed, another item, reads the same.
#[test]
fn an_item_whose_first_focus_ran_out_of_time_is_said() {
    let mut rig = Rig::listening_with(&[APP]);
    let twin = client(4);
    assert_eq!(msaa_focus(&mut rig, twin, "Edit"), ["ask 40 Read"]);
    drawn(&mut rig, 19, twin);
    assert_eq!(answers_focus(&mut rig, item(19)).said(), SAID);
    let ids = client(ITEM);
    assert_eq!(msaa_focus(&mut rig, ids, "Edit"), ["ask 40 Read"]);
    drawn(&mut rig, 20, ids);
    let read = StepOutcome::Done(committed_read(item(20)));
    let past = StepOutcome::Failed(Failure::PastDue);
    let did = rig.answer(APP, inputs::answered([read, past]));
    did.nothing();
    said_again(&mut rig);
}

/// The item whose reader ended has no node, which a new commit gives it, so it is
/// said.
#[test]
fn an_item_focused_again_once_its_reader_ended_is_said_again() {
    let mut rig = on_item();
    let ended = rig.step(Input::PipeEnded(rig.generation(APP)));
    assert_eq!(ended, ["close gone"]);
    let runs = rig.pass(std::time::Duration::ZERO);
    assert_eq!(runs, ["open 40", "launch Outpost"]);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    // The new outpost does not find it focused.
    rig.answer(APP, Outcome::NotThere).nothing();
    let ends = ["ended 40 6", "exited 6 Deliberate(PipeClosed)"];
    assert_eq!(rig.decided(), ends);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
    said_again(&mut rig);
}
