//! The rules a listener judges by as they change, and what it tells Core of
//! those it uses.

use verbatim_listener_logic::Input;
use verbatim_protocol::peer::fixtures::{rules, window_rules};
use verbatim_protocol::peer::{CancelReason, EventKind, FromListener, ToListener, WinEvent};
use verbatim_reader_rules::event::CheckedEvent;
use verbatim_rule_types::{ListenerRules, RulesGeneration, WindowRules};

use crate::protocol::rig::Listening;
use crate::protocol::{
    CHECK, Did, NEXT, READING, TERMINAL, focus_found, focused, read, root, token,
};

/// Gives the listener the rules of generation `number`.
fn given_rules(listening: &mut Listening, number: u64) {
    listening.input(Input::Core(ToListener::Rules(rules_of(number))));
}

/// The rules of generation `number`, which hold none.
fn rules_of(number: u64) -> ListenerRules {
    let windows = WindowRules {
        generation: generation(number),
        ..window_rules()
    };
    ListenerRules {
        windows: windows.into(),
        ..rules()
    }
}

fn generation(number: u64) -> RulesGeneration {
    serde_json::from_value(number.into()).expect("a generation")
}

/// What it has told since this was last asked of rules: the generation of each
/// event, and each word on those it uses.
fn told_of_rules(listening: &mut Listening) -> Vec<String> {
    let did = listening.did().into_iter();
    let told = did.filter_map(|did| match did {
        Did::Sent(FromListener::Event { rules, .. }) => Some(format!("event {rules}")),
        Did::Sent(FromListener::RulesInUse(used)) => {
            Some(format!("uses {} {}", used.newest(), used.oldest()))
        }
        _ => None,
    });
    told.collect()
}

/// Core's steps are judged by the rules the listener had as it was asked, though
/// it is given others before their worker takes them, and at each later hand-off.
#[test]
fn a_run_keeps_the_rules_it_was_asked_under() {
    let mut listening = focused();
    listening.steps(2, vec![read(&token(0))]);
    given_rules(&mut listening, 2);
    for last in [false, true] {
        let run = listening.steps_job(READING, 2, &[root(0)]);
        assert_eq!(run.rules().generation, generation(1));
        if last {
            listening.cancel(2, CancelReason::Withdrawn);
        }
        listening.ran(READING, run);
    }
    assert_eq!(told_of_rules(&mut listening), ["uses 2 2"]);
}

/// An event waiting behind a stuck check keeps the rules it was heard under, and
/// Core is told the rules in use as they change alone: at once as new ones come,
/// and once the last check of the older ends, behind its event.
#[test]
fn a_check_keeps_its_rules_and_core_is_told_which_are_in_use() {
    let mut listening = Listening::started(&[]);
    let stuck = listening.uia(EventKind::UiaFocus, "stuck");
    let waiting = listening.uia(EventKind::UiaElementSelected, "waiting");
    assert_eq!(told_of_rules(&mut listening), [""; 0]);
    given_rules(&mut listening, 2);
    assert_eq!(told_of_rules(&mut listening), ["uses 2 1"]);
    let later = listening.uia(EventKind::UiaFocus, "later");
    listening.win_event(WinEvent::Focus, (TERMINAL, -4));
    assert_eq!(told_of_rules(&mut listening), ["event 2"]);

    listening.check(CHECK, (&stuck, "stuck"), &[], &[]);
    listening.checked(CHECK, focus_found(&stuck, "stuck"));
    assert_eq!(told_of_rules(&mut listening), ["event 1"]);
    assert_eq!(
        listening.check_rules(CHECK).windows.generation,
        RulesGeneration::FIRST
    );
    listening.checked(CHECK, focus_found(&waiting, "waiting"));
    assert_eq!(told_of_rules(&mut listening), ["event 1", "uses 2 2"]);
    assert_eq!(
        listening.check_rules(CHECK).windows.generation,
        generation(2)
    );
    let found = CheckedEvent {
        rules: generation(2),
        ..focus_found(&later, "later")
    };
    listening.checked(CHECK, found);
    assert_eq!(told_of_rules(&mut listening), ["event 2"]);
}

/// A check judges by the refusals of the rules its event was heard under too,
/// though the listener was given others before it began.
#[test]
fn a_check_keeps_the_refusals_it_was_heard_under() {
    let refusals = serde_json::json!([{
        "programs": "Any",
        "rule": {
            "module": "Test",
            "id": "a",
            "rule": {"ByWindow": {"events": [{"Uia": "Focus"}], "when": null}},
        },
    }]);
    let refusing = ListenerRules {
        refusals: serde_json::from_value(refusals).expect("refusals"),
        ..rules_of(2)
    };
    let mut listening = Listening::started(&[]);
    listening.input(Input::Core(ToListener::Rules(refusing.clone())));
    listening.uia(EventKind::UiaFocus, "stuck");
    listening.uia(EventKind::UiaElementSelected, "waiting");
    given_rules(&mut listening, 3);
    assert_eq!(*listening.check_rules(CHECK), refusing);
    listening.panics(CHECK);
    assert_eq!(*listening.check_rules(NEXT), refusing);
    listening.panics(NEXT);
    assert_eq!(
        told_of_rules(&mut listening),
        ["uses 2 2", "uses 3 2", "uses 3 3"]
    );
}

/// A check that ends with no event, as its job panics or a later event of the
/// same kind takes the place of its own, uses no rules any more; with no check
/// of older rules, the new ones alone are in use at once.
#[test]
fn a_check_that_tells_nothing_leaves_its_rules() {
    let mut listening = Listening::started(&[]);
    given_rules(&mut listening, 2);
    assert_eq!(told_of_rules(&mut listening), ["uses 2 2"]);
    listening.uia(EventKind::UiaFocus, "stuck");
    given_rules(&mut listening, 3);
    listening.uia(EventKind::UiaLayoutInvalidated, "waiting");
    given_rules(&mut listening, 4);
    assert_eq!(told_of_rules(&mut listening), ["uses 3 2", "uses 4 2"]);
    assert_eq!(
        listening.check_rules(CHECK).windows.generation,
        generation(2)
    );
    let later = listening.uia(EventKind::UiaLayoutInvalidated, "waiting");
    // The event that waited is replaced, so the stuck check's alone are older.
    listening.panics(CHECK);
    assert_eq!(told_of_rules(&mut listening), ["uses 4 4"]);
    listening.release(NEXT, (0, 1));
    assert_eq!(
        listening.check_rules(NEXT).windows.generation,
        generation(4)
    );
    let found = CheckedEvent {
        rules: generation(4),
        ..focus_found(&later, "waiting")
    };
    listening.checked(NEXT, found);
    assert_eq!(told_of_rules(&mut listening), ["event 4"]);
}
