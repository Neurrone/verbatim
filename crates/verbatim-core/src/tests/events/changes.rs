//! A change of a UI Automation property is read as Core handles it, as NVDA's
//! handlers read the control again (`UIAHandler/__init__.py` 973 to 1064 and
//! `NVDAObjects/__init__.py` 1341 to 1419): what is said is the control's then,
//! and not what it was as the event was raised.

use verbatim_control_protocol::CommittedFocus;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{KeySeq, Role, State};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{AppFailure, Outcome, PropertyRead, RequestNumber, fixtures};

use super::values::{changes, property_now, reads};
use crate::commands::{Refused, Resolved};
use crate::features::StatesRead;
use crate::machinery::kinds::Teller;
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::tests::APP;
use crate::tests::effects::lines;
use crate::tests::inputs::{answered, answers, finds, first, focuses, hears, identified};
use crate::tests::rig::{Did, Rig};
use crate::{Decision, Goes, Input, KeySpeech, Press};

const READ: [&str; 1] = ["ask 40 Read"];

/// A focus on control 1, "c1", with its watch.
fn focused() -> (Rig, RequestNumber) {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let watch = rig.last(APP);
    (rig, watch)
}

fn text(text: &str) -> PropertyValue {
    PropertyValue::Text(text.to_owned())
}

/// Each property whose handler speaks, a value it is read as, and its speech.
fn spoken() -> [(PropertyId, PropertyValue, &'static str); 4] {
    let expanded = PropertyValue::States([State::Expanded].into_iter().collect());
    [
        (PropertyId::Name, text("new"), "say new"),
        (PropertyId::Value, text("new"), "say new"),
        (PropertyId::Description, text("new"), "say new"),
        (PropertyId::States, expanded, "say Expanded"),
    ]
}

/// A program raises the change and only then updates the property: the read,
/// made later, finds the new value, which is said, and once.
#[test]
fn a_change_says_what_the_control_is_as_it_is_handled() {
    for (property, value, says) in spoken() {
        let (mut rig, watch) = focused();
        changes(&mut rig, watch, property);
        assert_eq!(rig.pass(PUMP_MAX_DELAY), READ, "{property:?}");
        let did = reads(&mut rig, property, Ok(Some(value.clone())));
        assert_eq!(did, [says], "{property:?}");
        property_now(&mut rig, watch, property, value).nothing();
        assert_eq!(rig.decided(), [""; 0]);
    }
}

/// What Core holds of the focus after a change is what the change's read found:
/// the focus report gives it.
#[test]
fn the_focus_report_gives_what_a_change_read() {
    let (mut rig, watch) = focused();
    for (property, value, says) in spoken() {
        assert_eq!(property_now(&mut rig, watch, property, value), [says]);
    }
    // A read that fails leaves what was last read.
    for (property, ..) in spoken() {
        changes(&mut rig, watch, property);
        assert_eq!(rig.pass(PUMP_MAX_DELAY), READ);
        reads(&mut rig, property, Err(AppFailure::TimedOut)).nothing();
    }
    let CommittedFocus::Live { ancestry, .. } = rig.reducer.focus_report() else {
        panic!("the focus is committed");
    };
    let (focus, new) = (ancestry.focus, Ok(Some("new".to_owned())));
    assert_eq!(focus.entry.name, new);
    assert_eq!(focus.value, new);
    let expanded = [State::Expanded].into_iter().collect();
    assert_eq!(focus.entry.states, Ok(Some(expanded)));
}

/// A change of states told on the focus's watch, read as `role` and `states`.
#[track_caller]
fn states_read(
    rig: &mut Rig,
    watch: RequestNumber,
    role: Result<Role, AppFailure>,
    states: &[State],
) -> Did {
    changes(rig, watch, PropertyId::States);
    assert_eq!(rig.pass(PUMP_MAX_DELAY), READ);
    let states = states.iter().copied().collect();
    let read = answers::<StatesRead>([
        PropertyRead {
            id: PropertyId::Role,
            value: role.map(|role| Some(PropertyValue::Role(role))),
        },
        PropertyRead {
            id: PropertyId::States,
            value: Ok(Some(PropertyValue::States(states))),
        },
    ]);
    let read = Done::Read(identified(1, 1, read));
    rig.answer(APP, answered([StepOutcome::Done(read)]))
}

/// A button that gets a pressed state at its first press is a toggle button
/// from then on, so its release is said too: NVDA reads whether it has a toggle
/// state as it says its role (`NVDAObjects/UIA/__init__.py` 1898 to 1909). A
/// role that cannot be read is the one it had, as NVDA keeps the control type.
#[test]
fn a_change_of_states_is_said_by_the_role_read_with_them() {
    let (mut rig, watch) = focused();
    let toggle = Ok(Role::ToggleButton);
    let did = states_read(&mut rig, watch, toggle, &[State::Pressed]);
    assert_eq!(did, ["say Pressed"]);
    let unread = Err(AppFailure::TimedOut);
    let did = states_read(&mut rig, watch, unread, &[]);
    assert_eq!(did, ["say not Pressed"]);
}

/// Two changes before the first is handled say what the control is by then, and
/// once: the value between is not said, and one that is back as it was says
/// nothing. Core merges the changes of one property of one element that wait
/// together, as NVDA's rate limiter does, but the first here came to an idle
/// queue and so had its turn already: the second is read too, and finds nothing
/// new.
#[test]
fn changes_before_the_first_is_handled_say_only_the_last_value() {
    for (last, says) in [("C", &["say C", READ[0]][..]), ("c1", &READ)] {
        let (mut rig, watch) = focused();
        changes(&mut rig, watch, PropertyId::Name);
        changes(&mut rig, watch, PropertyId::Name);
        assert_eq!(rig.pass(PUMP_MAX_DELAY), READ);
        let did = reads(&mut rig, PropertyId::Name, Ok(Some(text(last))));
        assert_eq!(did, *says, "{last}");
        reads(&mut rig, PropertyId::Name, Ok(Some(text(last)))).nothing();
        assert!(rig.idle());
    }
}

/// A change during the read of another is a read of its own, which says
/// nothing when the first already found its value.
#[test]
fn a_change_during_a_read_is_read_after_it() {
    let (mut rig, watch) = focused();
    changes(&mut rig, watch, PropertyId::Name);
    assert_eq!(rig.pass(PUMP_MAX_DELAY), READ);
    changes(&mut rig, watch, PropertyId::Name);
    let first = reads(&mut rig, PropertyId::Name, Ok(Some(text("C"))));
    assert_eq!(first, ["say C"]);
    assert_eq!(rig.pass(PUMP_MAX_DELAY), READ);
    reads(&mut rig, PropertyId::Name, Ok(Some(text("C")))).nothing();
    assert!(rig.idle());
}

/// A control that has gone, or whose program does not answer, says nothing of
/// its change, and what was said of it is held: the same value read next is not
/// new, and another is.
#[test]
fn a_change_of_a_control_gone_or_hung_says_nothing() {
    for outcome in [|| Outcome::NotThere, || Outcome::NotResponding] {
        for (property, value, says) in spoken() {
            let (mut rig, watch) = focused();
            let did = property_now(&mut rig, watch, property, value.clone());
            assert_eq!(did, [says], "{property:?}");
            changes(&mut rig, watch, property);
            assert_eq!(rig.pass(PUMP_MAX_DELAY), READ);
            rig.answer(APP, outcome()).nothing();
            property_now(&mut rig, watch, property, value).nothing();
        }
    }
}

/// A property that cannot be read as its change is handled says nothing. NVDA
/// takes a name and a description as empty, so the old one read next is new
/// (`NVDAObjects/UIA/__init__.py` 1883 to 1932), and gives up a change of the
/// value, whose getter does not catch the failure (2358 to 2375), so what was
/// said is held; so are the states, which fail only where the type of the
/// control does.
#[test]
fn a_changed_property_that_cannot_be_read_says_nothing() {
    for (property, value, says) in spoken() {
        let (mut rig, watch) = focused();
        let did = property_now(&mut rig, watch, property, value.clone());
        assert_eq!(did, [says], "{property:?}");
        changes(&mut rig, watch, property);
        assert_eq!(rig.pass(PUMP_MAX_DELAY), READ);
        reads(&mut rig, property, Err(AppFailure::TimedOut)).nothing();
        let next = property_now(&mut rig, watch, property, value);
        if matches!(property, PropertyId::Name | PropertyId::Description) {
            assert_eq!(next, [says], "{property:?}");
        } else {
            next.nothing();
        }
        assert_eq!(rig.decided(), [""; 0]);
    }
}

/// A focus told while a change of the focus before it is read waits for that
/// read, as NVDA handles its events in order: the change is said, then the focus
/// is read. A change of the control it left says nothing, and is not read.
#[test]
fn a_change_is_said_before_the_focus_told_after_it_and_not_after_that_focus() {
    let (mut rig, watch) = focused();
    changes(&mut rig, watch, PropertyId::Name);
    assert_eq!(rig.pass(PUMP_MAX_DELAY), READ);
    focuses(&mut rig, 4, 1).nothing();
    let did = reads(&mut rig, PropertyId::Name, Ok(Some(text("new"))));
    assert_eq!(did, ["say new", "ask Listener Read Ancestors"]);
    changes(&mut rig, watch, PropertyId::Name);
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(hears(&mut rig, 4, 1, &[], end), READ);
    let committed = finds(&mut rig, 4, 1);
    assert_eq!(committed.said(), ["say c4"]);
    rig.pass(PUMP_MAX_DELAY).nothing();
    assert!(rig.idle());
}

/// A change told again after a focus elsewhere, while both and the focus wait,
/// keeps the earlier one's place, as NVDA's limiter does
/// (`nvdaHelper/local/UIAEventLimiter/rateLimitedEventHandler.cpp` 46 to 51), so
/// it is of a control that is still the focus: it is read once, after both, and
/// said, then the focus is.
#[test]
fn a_change_told_again_after_a_focus_elsewhere_is_said_before_that_focus() {
    let (mut rig, watch) = focused();
    changes(&mut rig, watch, PropertyId::Name);
    assert_eq!(rig.pass(PUMP_MAX_DELAY), READ);
    changes(&mut rig, watch, PropertyId::Description);
    focuses(&mut rig, 4, 1).nothing();
    changes(&mut rig, watch, PropertyId::Description);
    let replaced = Decision::Replaced(Teller::Follow(watch));
    assert_eq!(rig.decided(), lines(&[replaced]));
    let did = reads(&mut rig, PropertyId::Name, Ok(Some(text("new"))));
    assert_eq!(did, ["say new", READ[0]]);
    let did = reads(&mut rig, PropertyId::Description, Ok(Some(text("newest"))));
    assert_eq!(did, ["say newest", "ask Listener Read Ancestors"]);
    let end = ReaderCrossingWalkEnd::Exhausted;
    assert_eq!(hears(&mut rig, 4, 1, &[], end), READ);
    assert_eq!(finds(&mut rig, 4, 1).said(), ["say c4"]);
    rig.pass(PUMP_MAX_DELAY).nothing();
    assert!(rig.idle());
    assert_eq!(rig.decided(), [""; 0]);
}

/// A key pressed between a change and the same change told again does not cut
/// what is said of them: the newer change has the older one's place alone, and
/// its own key.
#[test]
fn a_change_told_again_after_a_key_is_said_for_that_key() {
    let (mut rig, watch) = focused();
    changes(&mut rig, watch, PropertyId::Name);
    assert_eq!(rig.pass(PUMP_MAX_DELAY), READ);
    changes(&mut rig, watch, PropertyId::Description);
    let key = KeySeq::new(9);
    let press = Press::new(key, Goes::NOT_NOW, rig.now, KeySpeech::Untouched, false);
    rig.step(Input::Pressed(press, Resolved::Refused(Refused::Unbound)))
        .nothing();
    changes(&mut rig, watch, PropertyId::Description);
    let did = reads(&mut rig, PropertyId::Name, Ok(Some(text("new"))));
    assert_eq!(did, ["say new", READ[0]]);
    assert_eq!(rig.latest_key, KeySeq::NONE_YET);
    let did = reads(&mut rig, PropertyId::Description, Ok(Some(text("newest"))));
    assert_eq!(did, ["say newest"]);
    assert_eq!(rig.latest_key, key);
    let replaced = Decision::Replaced(Teller::Follow(watch));
    assert_eq!(rig.decided(), lines(&[replaced]));
}

/// A change told again while nothing runs is claimed for the coming round, as
/// one that replaces none is, so a third before the pump is a job of its own.
#[test]
fn a_change_told_again_while_nothing_runs_is_not_replaced_before_the_pump() {
    let (mut rig, watch) = focused();
    changes(&mut rig, watch, PropertyId::Name);
    assert_eq!(rig.pass(PUMP_MAX_DELAY), READ);
    changes(&mut rig, watch, PropertyId::Description);
    let did = reads(&mut rig, PropertyId::Name, Ok(Some(text("new"))));
    assert_eq!(did, ["say new"]);
    changes(&mut rig, watch, PropertyId::Description);
    changes(&mut rig, watch, PropertyId::Description);
    let replaced = Decision::Replaced(Teller::Follow(watch));
    assert_eq!(rig.decided(), lines(&[replaced]));
    assert_eq!(rig.pass(PUMP_MAX_DELAY), READ);
    let did = reads(&mut rig, PropertyId::Description, Ok(Some(text("newest"))));
    assert_eq!(did, ["say newest", READ[0]]);
    reads(&mut rig, PropertyId::Description, Ok(Some(text("newest")))).nothing();
    assert!(rig.idle());
}

/// A change NVDA has no handler of reads nothing.
#[test]
fn a_change_with_nothing_to_say_reads_nothing() {
    for property in [PropertyId::ItemStatus, PropertyId::Suggestions] {
        let (mut rig, watch) = focused();
        let tell = fixtures::followed(fixtures::changed(property), 7);
        rig.followed_pumped(APP, watch, tell).nothing();
    }
}
