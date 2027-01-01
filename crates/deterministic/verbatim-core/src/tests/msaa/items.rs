//! A list item whose focus is told twice, as its list and itself both raise
//! one, or as the read after a menu finds it beside its own: said once while
//! nothing came between, and said again after anything that did
//! (`docs/parity/focus-events.md`, "Duplicate focus suppression").

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State};
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{AppFailure, EventKind, Outcome};

use super::{MSAA_READ, answers, candidate, client, drawn, msaa_focus, msaa_tell, object};
use crate::Input;
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::machinery::reducer::NoObject;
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
pub(in crate::tests) fn focused_as(rig: &mut Rig, number: u64, read: NodeRead) -> Vec<String> {
    let ids = client(ITEM);
    assert_eq!(msaa_focus(rig, ids, "Edit"), ["ask 40 Read"]);
    drawn(rig, number, ids);
    answers_focus(rig, read).said()
}

/// What the item says.
pub(in crate::tests) const SAID: [&str; 1] = ["say Bin Selected 3 of 5"];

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

/// The item read with no identity.
fn unnamed(number: u64) -> NodeRead {
    let failed = Err(AppFailure::TimedOut);
    with(item(number), PropertyId::MsaaAddress, failed)
}

/// Speech of a focus that nothing tells from another stays once that focus, told again
/// meanwhile, is an ancestor: NVDA asks whether it is one (`isAncestorOfCurrentFocus`,
/// `eventHandler.py` 208 to 218), and a repeat is no other control.
#[test]
fn speech_of_an_item_with_no_identity_told_twice_stays_when_the_focus_goes_inside_it() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focused_as(&mut rig, 20, unnamed(20)), SAID);
    assert_eq!(focused_as(&mut rig, 21, unnamed(21)), [""; 0]);
    assert_eq!(rig.decided(), ["repeat"]);
    assert_eq!(msaa_focus(&mut rig, client(7), "Edit"), ["ask 40 Read"]);
    drawn(&mut rig, 22, client(7));
    let inside = walk(Vec::new(), ReaderCrossingWalkEnd::Before(0));
    let read = committed_read(object(22, client(7), true));
    let did = answers(&mut rig, vec![read, inside]).all().concat();
    assert!(!did.contains("drop stale"), "{did}");
}

/// Speech of a focus that nothing tells from another is kept at the commit after it
/// while that focus is the foreground object too, as it is where the window in front could
/// not be read (`eventHandler.py` 404 to 408): NVDA asks `is` before `==`
/// (`isForegroundObject`, 240 to 242).
#[test]
fn speech_of_the_foreground_object_with_no_identity_stays() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focused_as(&mut rig, 20, unnamed(20)), SAID);
    assert_eq!(std::mem::take(&mut rig.no_foreground), [NoObject::Gone]);
    assert_eq!(msaa_focus(&mut rig, client(7), "Edit"), ["ask 40 Read"]);
    drawn(&mut rig, 22, client(7));
    let did = answers_focus(&mut rig, object(22, client(7), true)).all();
    assert!(!did.concat().contains("drop stale"), "{did:?}");
}

/// The list's focus, which finds its item, and the item's own, in one drain but
/// in a run each, so both join, as nodes 20 and 21, before the first is read.
#[track_caller]
fn both_queued(rig: &mut Rig) {
    assert_eq!(rig.step(Input::Probe(holding())), ["ask 40 Activate"]);
    let between = win(EventKind::StateChange, client(5));
    rig.heard(win(EventKind::MsaaFocus, client(0))).nothing();
    rig.heard(between).nothing();
    rig.heard(win(EventKind::MsaaFocus, client(ITEM))).nothing();
    let did = rig.answer(APP, activated());
    assert_eq!(did, ["say Ok(None)", &reads(&[9])]);
    assert_eq!(accepts(rig, &[9]), ["ask 40 Read"]);
    let tried = vec![Done::Read(candidate(20, client(ITEM), true))];
    assert_eq!(answers(rig, tried), [reads(&[9])]);
    assert_eq!(accepts(rig, &[9]), ["ask 40 Read"]);
    drawn(rig, 21, client(ITEM));
}

#[test]
fn an_items_two_focuses_queued_together_are_said_once() {
    let mut rig = Rig::listening_with(&[APP]);
    both_queued(&mut rig);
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

/// The unsaid focus is where the focus is, so the read a menu's end asked for
/// is needless, as after a commit of the same control.
#[test]
fn an_unsaid_focus_drops_the_waiting_read_after_a_menu() {
    let mut rig = on_item();
    menu_ends(&mut rig);
    unsaid_again(&mut rig, 21);
    rig.pass(FAKE).nothing();
}

/// The item's first focus was raised before a key and joined after it, so its
/// speech is not cut by that key: a second focus with no key since is unsaid.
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

/// Core with another item said, the twin, which reads as the item does.
fn on_twin() -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    let twin = client(4);
    assert_eq!(msaa_focus(&mut rig, twin, "Edit"), ["ask 40 Read"]);
    drawn(&mut rig, 19, twin);
    assert_eq!(answers_focus(&mut rig, item(19)).said(), SAID);
    rig
}

/// The first focus's job had no answer, so nothing was said of it, though
/// the control that stays committed, another item, reads the same.
#[test]
fn an_item_whose_first_focus_had_no_answer_is_said() {
    let mut rig = on_twin();
    let ids = client(ITEM);
    assert_eq!(msaa_focus(&mut rig, ids, "Edit"), ["ask 40 Read"]);
    drawn(&mut rig, 20, ids);
    rig.answer(APP, Outcome::NotResponding).nothing();
    let gave_up = "gave up focus after waiting: GaveUp(Unanswered(NotResponding))";
    assert_eq!(rig.decided(), [gave_up]);
    said_again(&mut rig);
}

/// The second focus joined as one that the first may stand for, which then gives up: it is
/// not compared with the twin, which stays committed.
#[test]
fn an_item_whose_first_focus_gave_up_as_the_second_waited_is_said() {
    let mut rig = on_twin();
    both_queued(&mut rig);
    assert_eq!(rig.answer(APP, Outcome::NotThere), [MSAA_READ]);
    let gave_up = "gave up focus after waiting: GaveUp(Unanswered(NotThere))";
    assert_eq!(rig.decided(), [gave_up]);
    assert_eq!(answers_focus(&mut rig, item(21)).said(), SAID);
}
