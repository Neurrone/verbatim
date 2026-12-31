//! What a caret event tells of the selection
//! (`features/editable_text/selection.rs`), by the sequences of typing over
//! it, selecting on and leaving that a caret event can meet.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{
    KeySeq, NewSelection, Order, Role, SelectedText, SelectionChange, SelectionDifference,
};
use verbatim_protocol::peer::batch::{Done, Missing, StepOutcome, StepRefusal};
use verbatim_protocol::peer::{
    EventKind, FromListener, Outcome, PropertyReads, RequestNumber, UiaEvent, fixtures,
};

use super::APP;
use super::caret::{classic_edit, edit_field, focused_edit_in};
use super::drain::carets::caret_drained;
use super::drain::{SWITCHED, accepts, reads, switch, win};
use super::inputs::{addressed, answered, focuses, has};
use super::keys::{deferred, held_by_the_hook};
use super::msaa::{client, provider};
use super::rig::{Did, Rig};
use super::rules::controls::module_with;
use super::rules::{begin_module, begin_with};
use super::settings::caret;
use crate::commands::{Refused, Resolved};
use crate::machinery::keys::RELEASE_AFTER;
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::sim::Key;
use crate::{Goes, Input, probe};

/// A caret event's read: the selection, and what it gained and lost.
const READ: &str = "ask 40 Caret CompareSelection";

/// What was selected, or not, and its text.
type Parts<'a> = &'a [(bool, &'a str)];

fn text(text: &str) -> SelectedText {
    SelectedText {
        text: text.to_owned(),
        characters: u32::try_from(text.chars().count()).expect("a short text"),
    }
}

/// The read's answer: `parts`, each selected or not, with the whole new
/// selection `now`, empty for none.
fn changed(parts: Parts<'_>, now: NewSelection) -> Vec<StepOutcome> {
    let parts = parts.iter().map(|(selected, part)| SelectionChange {
        selected: *selected,
        text: text(part),
    });
    let difference = SelectionDifference::Changed {
        start: Order::Same,
        end: Order::After,
        parts: parts.collect(),
        now,
    };
    vec![
        caret(),
        StepOutcome::Done(Done::CompareSelection(difference)),
    ]
}

/// "hello " was selected, and nothing is now.
fn typed_over() -> Vec<StepOutcome> {
    changed(&[(false, "hello ")], NewSelection::Nothing)
}

/// "a" was added to the selection, which is `now`.
fn extended(now: NewSelection) -> Vec<StepOutcome> {
    changed(&[(true, "a")], now)
}

/// A focused UI Automation text, with its follow, which the read of its text
/// was asked after.
fn element() -> (Rig, RequestNumber) {
    let rig = edit_field();
    let watch = rig.asked[rig.asked.len() - 2].1;
    (rig, watch)
}

/// A caret event of the focused UI Automation text, told on its follow.
#[track_caller]
fn in_element((rig, watch): &mut (Rig, RequestNumber)) {
    let tell = fixtures::followed(UiaEvent::TextSelectionChanged, 1);
    assert_eq!(rig.followed_pumped(APP, *watch, tell), [READ]);
}

/// A caret event of the focused classic edit control, drained.
#[track_caller]
fn in_edit(rig: &mut Rig) {
    assert_eq!(caret_drained(rig), [READ]);
}

/// The classic edit control's value changed: heard, and not yet drained.
fn value_heard(rig: &mut Rig) {
    rig.heard(win(EventKind::ValueChange, client(0))).nothing();
}

/// The same, drained and run by a pump.
#[track_caller]
fn value_run(rig: &mut Rig) {
    value_heard(rig);
    let drained = rig.pass(PUMP_MAX_DELAY);
    assert_eq!(drained, [reads(&[9])]);
    accepts(rig, &[9]).nothing();
    assert!(rig.idle());
}

/// Key `key`, a `modifier` or not, pressed and passed on, no command of its
/// own.
fn presses(rig: &mut Rig, key: u64, modifier: bool) {
    pressed(rig, key, Goes::NOW, modifier);
}

/// Key `key`, a `modifier` or not, pressed, which `goes` so.
fn pressed(rig: &mut Rig, key: u64, goes: Goes, modifier: bool) {
    let press = Key::at(rig.now)
        .number(key)
        .goes(goes)
        .modifier(modifier)
        .press();
    let _ = rig.step(Input::Pressed(press, Resolved::Refused(Refused::Unbound)));
}

#[track_caller]
fn answers(rig: &mut Rig, answer: Vec<StepOutcome>) -> Did {
    rig.answer(APP, answered(answer))
}

/// Each part is its own utterance, those gained first, and a lone character is
/// told as one, so that a space is named; a caret that moved
/// with nothing selected says nothing.
#[test]
fn a_change_says_what_was_selected_and_unselected() {
    let said: [(Parts<'_>, &[&str]); 5] = [
        (&[(true, "a")], &["say Selected(Character(\"a\"))"]),
        (&[(false, "a")], &["say Unselected(Character(\"a\"))"]),
        (
            &[(true, "new"), (false, "old")],
            &[
                "say Selected(Text(\"new\"))",
                "say Unselected(Text(\"old\"))",
            ],
        ),
        (&[(true, " ")], &["say Selected(Character(\" \"))"]),
        (&[], &[]),
    ];
    for (parts, said) in said {
        let mut element = element();
        in_element(&mut element);
        let mut rig = element.0;
        assert_eq!(
            answers(&mut rig, changed(parts, NewSelection::NotAsked)),
            said
        );
        assert!(rig.idle());
    }
}

/// Both ends the same, two selections that cannot be compared, or a selection
/// that cannot be read: nothing is said.
#[test]
fn no_change_known_says_nothing() {
    let refused = StepOutcome::Refused(StepRefusal::OutsideText);
    let gone = || StepOutcome::NotThere(Missing::Object);
    let same = StepOutcome::Done(Done::CompareSelection(SelectionDifference::Unchanged));
    for answer in [
        vec![caret(), same],
        vec![caret(), refused],
        vec![gone(), gone()],
    ] {
        let mut element = element();
        in_element(&mut element);
        answers(&mut element.0, answer).nothing();
        assert!(element.0.idle());
        // It is told by the next.
        in_element(&mut element);
    }
}

/// "x" typed over a selection in a classic edit control: the value change
/// runs first and sets the flag, which the change of the selection spends.
#[test]
fn typing_over_a_selection_says_it_was_removed() {
    let mut rig = classic_edit(false);
    value_run(&mut rig);
    in_edit(&mut rig);
    assert_eq!(answers(&mut rig, typed_over()), ["say SelectionRemoved"]);
    in_edit(&mut rig);
    let now = NewSelection::NotAsked;
    assert_eq!(
        answers(&mut rig, extended(now)),
        ["say Selected(Character(\"a\"))"]
    );
}

/// The same of an edit field that a rule alone makes one, its window's class being none
/// that Core knows: NVDA's class takes the change of value as a change of the text
/// (`NVDAObjects/IAccessible/__init__.py` 2019 to 2023), whatever chose it.
#[test]
fn typing_over_a_selection_in_an_edit_field_by_a_rule_says_the_same() {
    let field = [(
        "window-class = \"Button\"",
        "add-behaviours = \"editable-text\"",
    )];
    let mut module = module_with("msaa", &field, "").expect("rules that load");
    let rigs = super::rig::rigs_module();
    let rigs = &rigs.outcome().expect("it loads").module().window_rules;
    module.window_rules.clone_from(rigs);
    module.applications = verbatim_rule_types::Applications::Any;
    let mut rig = Rig::listening_with(&[APP]);
    begin_module(&mut rig, module);
    let mut rig = focused_edit_in(rig, "Button", false);
    value_run(&mut rig);
    in_edit(&mut rig);
    assert_eq!(answers(&mut rig, typed_over()), ["say SelectionRemoved"]);
}

/// The same, the caret event first: the drain finds the value changes
/// waiting, however many, and each is ignored as it runs, counted already.
#[test]
fn a_value_change_waiting_is_counted_once() {
    for waiting in [1, 2] {
        let mut rig = classic_edit(false);
        in_edit(&mut rig);
        for _ in 0..waiting {
            value_heard(&mut rig);
        }
        assert_eq!(answers(&mut rig, typed_over()), [reads(&[9])]);
        assert_eq!(accepts(&mut rig, &[9]), ["say SelectionRemoved"]);
        // Each runs at the next pump.
        rig.pass(PUMP_MAX_DELAY).nothing();
        assert!(rig.idle());
        // Two in one drain are one, as NVDA's limiter keeps them.
        assert_eq!(rig.decided().len(), waiting - 1);
        in_edit(&mut rig);
        let now = NewSelection::NotAsked;
        assert_eq!(
            answers(&mut rig, extended(now)),
            ["say Selected(Character(\"a\"))"]
        );
    }
}

/// A value change that a rule refuses is no change of the text, so the words stay
/// those of what was selected: as Eclipse tells one when its selection alone changed.
/// An edit field's value is not read, so the rule is judged with no read before it.
#[test]
fn a_refused_value_change_leaves_the_words_as_they_are() {
    for (role, refused) in [(Role::EditableText, true), (Role::Button, false)] {
        let mut rig = classic_edit(false);
        let rules = begin_with(
            &mut rig,
            "backend = \"msaa\"\n[event-rules.match]\nkind = \"value-change\"\n\
             window-class = \"Edit\"\nrole = \"editable-text\"",
        );
        let tell = Box::new(win(EventKind::ValueChange, client(0)));
        rig.tells(FromListener::Event { rules, tell }).nothing();
        assert_eq!(rig.pass(PUMP_MAX_DELAY), [reads(&[9])]);
        // The rules began anew, so the window's own reader is chosen anew.
        assert_eq!(accepts(&mut rig, &[9]), ["ask 40 Read"]);
        let now = rig.now.0;
        assert_eq!(provider(&mut rig, false, now), ["ask 40 Read"]);
        let role = PropertyReads(vec![has(PropertyId::Role, PropertyValue::Role(role))]);
        let read = addressed(fixtures::node_read(20, 9, role), client(0));
        answers(&mut rig, vec![StepOutcome::Done(Done::Read(read))]).nothing();
        let by: &[&str] = &["by test refused: refused by its object"];
        assert_eq!(rig.decided(), if refused { by } else { &[] });
        in_edit(&mut rig);
        let did = answers(&mut rig, extended(NewSelection::NotAsked)).all();
        let said = if refused {
            "say Selected(Character(\"a\"))"
        } else {
            // General words, which name the whole of the selection.
            READ
        };
        assert_eq!(did, [said]);
    }
}

/// General words name the whole new selection, which is asked for only then:
/// once for what was gained, and once more in place of what was lost.
#[test]
fn general_words_name_the_new_selection() {
    let mut rig = classic_edit(false);
    value_run(&mut rig);
    in_edit(&mut rig);
    let answer = |now| changed(&[(true, "ld"), (false, "hello ")], now);
    assert_eq!(rig.read.as_deref(), Some("whole: false"));
    assert_eq!(answers(&mut rig, answer(NewSelection::NotAsked)), [READ]);
    assert_eq!(rig.read.as_deref(), Some("whole: true"));
    let now = NewSelection::Text(text("world"));
    assert_eq!(
        answers(&mut rig, answer(now)),
        [
            "say Selected(Text(\"world\"))",
            "say SelectedInstead(Text(\"world\"))"
        ]
    );
}

/// The selection put back before the whole of it is read is no change: nothing
/// is said, and the flag stays.
#[test]
fn a_selection_put_back_before_its_whole_is_read_says_nothing() {
    let mut rig = classic_edit(false);
    value_run(&mut rig);
    in_edit(&mut rig);
    assert_eq!(answers(&mut rig, extended(NewSelection::NotAsked)), [READ]);
    let same = StepOutcome::Done(Done::CompareSelection(SelectionDifference::Unchanged));
    answers(&mut rig, vec![caret(), same]).nothing();
    in_edit(&mut rig);
    assert_eq!(answers(&mut rig, typed_over()), ["say SelectionRemoved"]);
}

/// Control+X, then Shift+Control+Right during its caret event's read, which
/// sees both: the words belong to the last key, so that its cut does not lose
/// them. A modifier alone, which changes nothing, still cuts them.
#[test]
fn the_words_belong_to_the_newest_key_the_read_could_see() {
    for classic in [false, true] {
        for (modifiers, latest) in [([true, false], 9), ([true, true], 1)] {
            let mut rig = if classic {
                let mut rig = classic_edit(false);
                presses(&mut rig, 1, false);
                in_edit(&mut rig);
                rig
            } else {
                let mut element = element();
                presses(&mut element.0, 1, false);
                in_element(&mut element);
                element.0
            };
            presses(&mut rig, 8, modifiers[0]);
            presses(&mut rig, 9, modifiers[1]);
            let now = NewSelection::NotAsked;
            assert_eq!(
                answers(&mut rig, extended(now)),
                ["say Selected(Character(\"a\"))"]
            );
            assert_eq!(rig.latest_key, KeySeq::new(latest), "{classic}");
        }
    }
}

/// A key the application has not had, held for a command, deferred behind one
/// that is, or taken by a command, cannot show in the read: its cut still ends
/// the words, as NVDA's does. The held key and the one behind it count once
/// they went, here as the hold's time ran out.
#[test]
fn a_key_the_application_has_not_had_cuts_the_words() {
    let runs = || Resolved::Runs(probe::Job::new("silent", async |_| Ok(())).into());
    for (way, latest) in [("held", 1), ("behind", 1), ("command", 1), ("let go", 9)] {
        let mut element = element();
        presses(&mut element.0, 1, false);
        in_element(&mut element);
        let mut rig = element.0;
        if way == "command" {
            let press = Key::at(rig.now).number(9).press();
            let _ = rig.step(Input::Pressed(press, runs()));
        } else {
            let held = held_by_the_hook(&rig, 8);
            let _ = rig.step(Input::Pressed(held, runs()));
            if way != "held" {
                pressed(&mut rig, 9, Goes::NOT_NOW, false);
                let _ = rig.step(deferred(9, true));
            }
            if way == "let go" {
                assert_eq!(rig.pass(RELEASE_AFTER), ["keys held 8, down 9"]);
            }
        }
        let said = "say Selected(Character(\"a\"))";
        let did: &[&str] = match way {
            "held" => &[said, "keys held 8"],
            "behind" => &[said, "keys held 8, down 9"],
            _ => &[said],
        };
        assert_eq!(
            answers(&mut rig, extended(NewSelection::NotAsked)),
            *did,
            "{way}"
        );
        assert_eq!(rig.latest_key, KeySeq::new(latest), "{way}");
    }
}

/// A UI Automation text's value change never makes the words general, neither one
/// that ran before its caret event nor one that waits as that runs: not what was
/// selected, nor what a selection typed over lost, the words that a counted change
/// would alter with no text of the whole selection read.
#[test]
fn an_elements_value_change_leaves_the_words_as_they_are() {
    let extended = extended(NewSelection::NotAsked);
    for (answer, said) in [
        (extended, "say Selected(Character(\"a\"))"),
        (typed_over(), "say Unselected(Text(\"hello \"))"),
    ] {
        let mut element = element();
        let value = || super::inputs::follow_change(EventKind::ValueChange, 1);
        let (rig, watch) = &mut element;
        rig.followed_pumped(APP, *watch, value()).nothing();
        in_element(&mut element);
        let (mut rig, watch) = element;
        rig.followed(APP, watch, value()).nothing();
        assert_eq!(answers(&mut rig, answer), [said]);
    }
}

/// A focus that waits before the read says nothing of the selection, and reads
/// nothing.
#[test]
fn a_focus_waiting_before_the_read_asks_nothing() {
    let (mut rig, watch) = element();
    let tell = super::inputs::follow_change(EventKind::NameChange, 1);
    rig.followed(APP, watch, tell).nothing();
    let tell = fixtures::followed(UiaEvent::TextSelectionChanged, 1);
    rig.followed(APP, watch, tell).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["ask 40 Read"]);
    // The focus comes while the event before the caret's is read for.
    focuses(&mut rig, 5, 5).nothing();
    let name = PropertyValue::Text("c1".to_owned());
    let name = super::inputs::change_read(&rig, PropertyId::Name, Ok(Some(name)));
    assert_eq!(rig.answer(APP, name), ["ask Listener Read Ancestors"]);
}

/// A focus or a desktop switch that waits as the drain ends says nothing of the
/// selection.
#[test]
fn a_waiting_focus_or_desktop_switch_says_nothing() {
    let mut rig = classic_edit(false);
    in_edit(&mut rig);
    focuses(&mut rig, 5, 5).nothing();
    // The focus runs next, with nothing said before it.
    let next = answers(&mut rig, typed_over());
    assert_eq!(next, ["ask Listener Read Ancestors"]);

    // Nor is the whole selection asked for, as it is after a change of the text.
    let mut rig = classic_edit(false);
    value_run(&mut rig);
    in_edit(&mut rig);
    rig.heard(switch()).nothing();
    let did = answers(&mut rig, extended(NewSelection::NotAsked));
    assert_eq!(did, [reads(&[9])]);
    assert_eq!(accepts(&mut rig, &[9]), SWITCHED);
}

/// A program that did not answer says nothing, and the next event compares
/// with the selection held before.
#[test]
fn an_unanswered_read_says_nothing() {
    let mut element = element();
    in_element(&mut element);
    element.0.answer(APP, Outcome::NotResponding).nothing();
    in_element(&mut element);
}

/// A focus committed and not announced, as one that a rule silenced, tells no
/// change of its selection, and no change of its text is remembered: once it
/// is announced, "x" typed before says nothing of what is selected after.
#[test]
fn a_focus_not_announced_tells_nothing() {
    let mut rig = classic_edit(false);
    value_run(&mut rig);
    rig.does(|cx| {
        cx.change(|core| {
            let node = core.focus.node().expect("a focus");
            core.focus.unannounced(&node);
        });
    })
    .nothing();
    caret_drained(&mut rig).nothing();
    value_run(&mut rig);
    let announced = rig.probe(|mut cx| async move {
        let node = cx.read(|core| core.focus.node()).expect("a focus");
        let _ = cx.focus_text(&node).await;
        Ok(())
    });
    assert_eq!(announced, ["ask 40 Caret ReadRange ReadText"]);
    let line = super::settings::line("alpha");
    let gone = StepOutcome::NotThere(Missing::Object);
    answers(&mut rig, vec![caret(), gone, line]).nothing();
    in_edit(&mut rig);
    let now = NewSelection::NotAsked;
    assert_eq!(
        answers(&mut rig, extended(now)),
        ["say Selected(Character(\"a\"))"]
    );
}
