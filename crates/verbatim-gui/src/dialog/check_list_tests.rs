//! The Verbatim keys, a list of check boxes, over the pages Verbatim has.

use std::borrow::Cow;

use verbatim_config::Settings;

use super::tests::{OFF, ON, answer, at, change, keep, open, shown, view};
use super::*;

const CAPS_LOCK: &str = "verbatim_keys.caps_lock";
const NUMPAD_INSERT: &str = "verbatim_keys.numpad_insert";
const INSERT: &str = "verbatim_keys.insert";
const LAYOUT: &str = "keyboard.layout";

/// The three with these values, in the list's order.
fn keys(values: [ConfigValue; 3]) -> Vec<Change> {
    let names = [CAPS_LOCK, NUMPAD_INSERT, INSERT];
    let changes = names.into_iter().zip(values);
    let changes = changes.map(|(name, value)| Change {
        setting: SettingAt::own(name),
        value,
    });
    changes.collect()
}

/// What the user is told with no key checked.
fn none_checked() -> Failure {
    let message = |id| Words::Message(Cow::Borrowed(id));
    Failure::AgainstRule {
        rule: message("keyboard-no-verbatim-key"),
        page: message("settings-category-keyboard"),
        list: message("keyboard-verbatim-keys"),
    }
}

/// Core judges the Verbatim keys together and fills in one it was not told of by the
/// layout, so what is sent is the list as the user sees it.
#[test]
fn a_change_of_one_check_box_sends_the_list_as_it_is_shown() {
    let mut dialog = open();
    dialog.edited(at(CAPS_LOCK), 1);
    let (number, changes) = keep(dialog.apply());
    assert_eq!(changes, keys([ON, ON, ON]));
    // One changed while they are on their way sends them all again, as they are then.
    dialog.edited(at(INSERT), 0);
    let kept = shown(&[(CAPS_LOCK, ON)]);
    dialog.take(&[answer(number, kept, &[])]);
    assert_eq!(view(&dialog, INSERT).position, Some(0));
    let (number, changes) = keep(dialog.apply());
    assert_eq!(changes, keys([ON, ON, OFF]));
    dialog.take(&[answer(
        number,
        shown(&[(CAPS_LOCK, ON), (INSERT, OFF)]),
        &[],
    )]);
    let (_, changes) = keep(dialog.apply());
    assert_eq!(changes, [], "what was kept is not sent again");
}

/// A list the user did not touch is not sent, so the keys stay the layout's own, and
/// the list shows those of the new one.
#[test]
fn a_change_of_layout_alone_leaves_the_keys_to_the_layout() {
    let mut dialog = open();
    assert_eq!(view(&dialog, CAPS_LOCK).position, Some(0));
    dialog.edited(at(LAYOUT), 1);
    let (number, changes) = keep(dialog.apply());
    let laptop = ConfigValue::Text("laptop".to_owned());
    assert_eq!(changes, [change(LAYOUT, &laptop)]);
    dialog.take(&[answer(number, shown(&[(LAYOUT, laptop)]), &[])]);
    assert_eq!(view(&dialog, CAPS_LOCK).position, Some(1));
}

/// With no key checked the user hears the rule once, nothing of the keep is taken, and
/// the list stays as they left it until they check one.
#[test]
fn none_checked_is_told_of_by_the_rule_and_all_waits_again() {
    let mut dialog = open();
    dialog.edited(at(LAYOUT), 1);
    dialog.edited(at(NUMPAD_INSERT), 0);
    dialog.edited(at(INSERT), 0);
    let (number, changes) = keep(dialog.ok());
    let refused = Settings::default().with(&changes);
    let problems = refused.expect_err("no key is left");
    assert_eq!(problems.len(), 3);
    let taken = dialog.take(&[answer(number, shown(&[]), &problems)]);
    assert_eq!(
        (taken.next, taken.failures),
        (Next::Stay, vec![none_checked()])
    );
    assert_eq!(view(&dialog, INSERT).position, Some(0));
    dialog.edited(at(CAPS_LOCK), 1);
    let (_, changes) = keep(dialog.ok());
    assert_eq!(changes[1..], keys([ON, OFF, OFF]));
    assert_eq!(changes[0].setting, SettingAt::own(LAYOUT));
}

/// A refusal of another control beside it is told of as ever.
#[test]
fn a_refusal_beside_the_rules_is_told_of_too() {
    let mut dialog = open();
    dialog.edited(at(INSERT), 0);
    let (number, _) = keep(dialog.ok());
    let refused = [INSERT, LAYOUT].map(|name| Problem::NotAllowed(SettingAt::own(name)));
    let taken = dialog.take(&[answer(number, shown(&[]), &refused)]);
    let label = Words::Message(Cow::Borrowed("keyboard-layout"));
    let not_taken = Failure::NotTaken(vec![label], Asker::Settings);
    assert_eq!(taken.failures, [none_checked(), not_taken]);
}
