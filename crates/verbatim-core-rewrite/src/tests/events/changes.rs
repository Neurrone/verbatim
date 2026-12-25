//! A change of a UI Automation property is read as Core handles it, as NVDA's
//! handlers read the control again (`UIAHandler/__init__.py` 973 to 1064 and
//! `NVDAObjects/__init__.py` 1341 to 1419): what is said is the control's then,
//! and not what it was as the event was raised.

use verbatim_model::State;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{AppFailure, Outcome, RequestNumber, fixtures};

use super::values::{changes, property_now, reads};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::tests::APP;
use crate::tests::inputs::{finds, first, focuses, hears};
use crate::tests::rig::Rig;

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

/// Two changes before the first is handled say what the control is by then, and
/// once: the value between is not said, and one that is back as it was says
/// nothing. As NVDA's queue merges nothing, the second is read too, and finds
/// nothing new.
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

/// A change NVDA has no handler of reads nothing.
#[test]
fn a_change_with_nothing_to_say_reads_nothing() {
    for property in [PropertyId::ItemStatus, PropertyId::Suggestions] {
        let (mut rig, watch) = focused();
        let tell = fixtures::followed(fixtures::changed(property), 7);
        rig.followed_pumped(APP, watch, tell).nothing();
    }
}
