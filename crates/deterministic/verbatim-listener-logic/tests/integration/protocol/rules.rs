//! The rules a listener judges by as they change, and what it tells Core of
//! those it uses.

use verbatim_listener_logic::Input;
use verbatim_model::objects::objid;
use verbatim_protocol::peer::fixtures::{rules, window_rules};
use verbatim_protocol::peer::{CancelReason, EventKind, FromListener, ToListener, WinEvent};
use verbatim_reader_rules::event::CheckedEvent;
use verbatim_rule_types::{ListenerRules, RulesGeneration, WindowRules};

use crate::protocol::rig::{Listening, conhost};
use crate::protocol::{
    CHECK, Did, NEXT, READING, TERMINAL, focus_found, focused, read, root, token,
};

/// Gives the listener the rules of generation `number`.
fn given_rules(listening: &mut Listening, number: u64) {
    listening.input(Input::Core(ToListener::Rules(rules_of(number))));
}

/// The hook thread takes the refusals it was sent.
fn hook_follows(listening: &mut Listening) -> Vec<String> {
    let told = told_of_rules(listening);
    listening.refusals_taken();
    [told, told_of_rules(listening)].concat()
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
    told_in(listening.did())
}

/// The same in `did`.
fn told_in(did: Vec<Did>) -> Vec<String> {
    let told = did.into_iter().filter_map(|did| match did {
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
    assert_eq!(hook_follows(&mut listening), ["uses 2 1", "uses 2 2"]);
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
    // The hook thread's word changes nothing while the checks of the older last.
    assert_eq!(hook_follows(&mut listening), ["uses 2 1"]);
    let later = listening.uia(EventKind::UiaFocus, "later");
    listening.win_event(WinEvent::Focus, (TERMINAL, objid::CLIENT));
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

/// An event is told with the rules of its own check, neither the newest nor the
/// oldest in use: another application's check, still under way, has those.
#[test]
fn an_event_names_the_rules_of_its_own_check_beside_anothers_older_one() {
    let mut listening = Listening::started(&[]);
    let stuck = listening.uia(EventKind::UiaFocus, "stuck");
    given_rules(&mut listening, 2);
    assert_eq!(hook_follows(&mut listening), ["uses 2 1"]);
    listening.process = conhost();
    let answered = listening.uia(EventKind::UiaFocus, "answered");
    given_rules(&mut listening, 3);
    assert_eq!(hook_follows(&mut listening), ["uses 3 1"]);

    let of_stuck = listening.check_rules(CHECK).windows.generation;
    let of_answered = listening.check_rules(NEXT).windows.generation;
    assert_eq!([of_stuck, of_answered], [generation(1), generation(2)]);
    let found = CheckedEvent {
        rules: of_answered,
        ..focus_found(&answered, "answered")
    };
    listening.checked(NEXT, found);
    assert_eq!(told_of_rules(&mut listening), ["event 2"]);
    listening.checked(CHECK, focus_found(&stuck, "stuck"));
    assert_eq!(told_of_rules(&mut listening), ["event 1", "uses 3 3"]);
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
    assert_eq!(hook_follows(&mut listening), ["uses 2 1", "uses 2 2"]);
    given_rules(&mut listening, 3);
    assert_eq!(hook_follows(&mut listening), ["uses 3 2"]);
    assert_eq!(*listening.check_rules(CHECK), refusing);
    listening.panics(CHECK);
    assert_eq!(*listening.check_rules(NEXT), refusing);
    listening.panics(NEXT);
    assert_eq!(told_of_rules(&mut listening), ["uses 3 3"]);
}

/// A check that ends with no event, as its job panics or a later event of the
/// same kind takes the place of its own, uses no rules any more; with no check
/// of older rules, the new ones alone are in use once the hook thread has theirs.
#[test]
fn a_check_that_tells_nothing_leaves_its_rules() {
    let mut listening = Listening::started(&[]);
    given_rules(&mut listening, 2);
    assert_eq!(hook_follows(&mut listening), ["uses 2 1", "uses 2 2"]);
    listening.uia(EventKind::UiaFocus, "stuck");
    given_rules(&mut listening, 3);
    assert_eq!(hook_follows(&mut listening), ["uses 3 2"]);
    listening.uia(EventKind::UiaLayoutInvalidated, "waiting");
    given_rules(&mut listening, 4);
    assert_eq!(hook_follows(&mut listening), ["uses 4 2"]);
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

/// Until its hook thread has the new refusals, a `WinEvent` names the older rules, by
/// which that thread judged it, and a UI Automation event is judged by the new ones;
/// Core is told at once that both are in use, and a `Barrier` waits. Rules given
/// meanwhile are taken in their turn.
#[test]
fn a_win_event_names_the_rules_the_hook_thread_has() {
    let mut listening = Listening::started(&[]);
    given_rules(&mut listening, 2);
    given_rules(&mut listening, 3);
    listening.win_event(WinEvent::Focus, (TERMINAL, objid::CLIENT));
    assert_eq!(
        told_of_rules(&mut listening),
        ["uses 2 1", "uses 3 1", "event 1"]
    );
    listening.uia(EventKind::UiaFocus, "later");
    listening.barrier(9);
    let _ = listening.did();
    assert_eq!(
        listening.check_rules(CHECK).windows.generation,
        generation(3)
    );
    listening.panics(CHECK);
    let _ = listening.did();
    for (uses, idles) in [(2, false), (3, true)] {
        listening.refusals_taken();
        listening.win_event(WinEvent::Focus, (TERMINAL, objid::CLIENT));
        let did = listening.did();
        let idle = did
            .iter()
            .any(|did| matches!(did, Did::Sent(FromListener::Answer(_))));
        assert_eq!(idle, idles, "{did:?}");
        assert_eq!(
            told_in(did),
            [format!("uses 3 {uses}"), format!("event {uses}")]
        );
    }
}

/// Refusals the hook thread was not sent, or took before, are a defect logged, and
/// change nothing.
#[test]
fn refusals_never_sent_are_a_defect() {
    let mut listening = Listening::started(&[]);
    for unsent in [1, 2] {
        listening.input(Input::RefusalsTaken(generation(unsent)));
        let did = listening.did();
        assert!(matches!(did[..], [Did::Defect(_)]), "{did:?}");
    }
    listening.win_event(WinEvent::Focus, (TERMINAL, objid::CLIENT));
    assert_eq!(told_of_rules(&mut listening), ["event 1"]);
}
