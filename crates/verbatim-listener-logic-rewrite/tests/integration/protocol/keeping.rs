//! The elements and probes a check keeps, and when each is released.

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::{
    CancelReason, EventKind, NoAnswer, ReaderChecked, ReaderKept, ReaderTold,
};
use verbatim_reader_rules_rewrite::arena::Lent;
use verbatim_reader_rules_rewrite::event::{CheckedElement, CheckedEvent};
use verbatim_reader_rules_rewrite::rig::{Given, unopened};

use crate::protocol::rig::Listening;
use crate::protocol::{
    CHECK, Did, EDIT, Expected, KEY, NEXT, READING, event, first_event, focus_found, focus_told,
    focused, job_worked, node_window, none_kept, probe, read, read_by, results, root, token,
    token_in,
};

/// The listener keeps each window's probe, by its window, for the checks
/// after, while it stands: one begun more than its life before a check's
/// answer is dropped.
#[test]
fn each_windows_probe_is_kept_for_the_next_checks_within_its_life() {
    const PANE: WindowHandle = WindowHandle::of::<34>();
    let pane_id = verbatim_protocol::peer::fixtures::element_key(&[42, 34]);
    let mut listening = Listening::started(&[]);
    let about = listening.about(EventKind::UiaFocus);
    listening.uia_with(about.clone(), "pane", pane_id.clone());
    assert_eq!(listening.did(), first_event(KEY));
    listening.check_of(CHECK, (&about, "pane", pane_id.clone()), &[], &[]);
    let pane_window = node_window(PANE);
    let pane = CheckedEvent {
        runtime_id: pane_id.clone(),
        element: CheckedElement::Placed(Lent::placed(unopened("pane"), pane_window)),
        probe: Some(probe(PANE, 0)),
        ..focus_found(&about, "pane")
    };
    listening.checked(CHECK, pane);
    let told = Expected {
        element: ReaderTold::Element {
            token: token_in(0, PANE),
            runtime_id: pane_id,
        },
        checked: ReaderChecked {
            probe: Some(probe(PANE, 0)),
            keyboard_focus: Some(Ok(true)),
            kept: none_kept(),
            worked: job_worked(),
        },
        ..focus_told(&about, KEY, 0, none_kept())
    };
    assert_eq!(listening.did(), [event(told)]);

    let edit = listening.uia(EventKind::UiaFocus, "edit");
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    listening.check(CHECK, (&edit, "edit"), &[probe(PANE, 0)], &[]);
    listening.checked(CHECK, focus_found(&edit, "edit"));
    assert_eq!(
        listening.did(),
        [event(focus_told(&edit, KEY, 1, none_kept()))]
    );

    // Both stand for the next check; the answer that comes after their
    // life keeps only the probe it brings.
    let late = listening.uia(EventKind::UiaFocus, "late");
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    let both = [probe(EDIT, 0), probe(PANE, 0)];
    listening.check(CHECK, (&late, "late"), &both, &[root(1)]);
    listening.now = 500_001;
    let fresh = probe(EDIT, 500_001);
    let found = CheckedEvent {
        probe: Some(fresh),
        kept: vec![(root(1), Ok(true))],
        ..focus_found(&late, "late")
    };
    listening.checked(CHECK, found);
    let told = Expected {
        checked: ReaderChecked {
            probe: Some(fresh),
            keyboard_focus: Some(Ok(true)),
            kept: ReaderKept::from_iter([(token(1), Ok(true))]),
            worked: job_worked(),
        },
        ..focus_told(&late, KEY, 2, none_kept())
    };
    assert_eq!(listening.did(), [event(told)]);
    let last = listening.uia(EventKind::UiaFocus, "last");
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    listening.check(CHECK, (&last, "last"), &[fresh], &[root(1), root(2)]);
    let found = CheckedEvent {
        kept: vec![(root(1), Ok(false)), (root(2), Ok(true))],
        ..focus_found(&last, "last")
    };
    listening.checked(CHECK, found);
    let kept = ReaderKept::from_iter([(token(1), Ok(false)), (token(2), Ok(true))]);
    let told = Expected {
        checked: ReaderChecked {
            probe: Some(probe(EDIT, 0)),
            keyboard_focus: Some(Ok(true)),
            kept,
            worked: job_worked(),
        },
        ..focus_told(&last, KEY, 3, none_kept())
    };
    assert_eq!(listening.did(), [event(told)]);
}

/// A focus's check is lent each element kept for a focus event with its
/// runtime id, and none of another runtime id nor of another kind of event,
/// a selection's here, which is never the last queued focus; the focus is
/// told with each one's answer.
#[test]
fn a_focus_event_answers_for_each_kept_element_with_its_runtime_id() {
    let mut listening = focused();
    let selected = listening.uia(EventKind::UiaElementSelected, "selected");
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    listening.check(
        CHECK,
        (&selected, "selected"),
        &[probe(EDIT, 0)],
        &[root(0)],
    );
    // A selection reads no focus.
    let found = CheckedEvent {
        keyboard_focus: None,
        ..focus_found(&selected, "selected")
    };
    listening.checked(CHECK, found);
    let told = Expected {
        checked: ReaderChecked {
            probe: Some(probe(EDIT, 0)),
            keyboard_focus: None,
            kept: none_kept(),
            worked: job_worked(),
        },
        ..focus_told(&selected, KEY, 1, none_kept())
    };
    assert_eq!(listening.did(), [event(told)]);

    let other_id = verbatim_protocol::peer::fixtures::element_key(&[42, 99]);
    let about = listening.about(EventKind::UiaFocus);
    listening.uia_with(about.clone(), "other", other_id.clone());
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    listening.check_of(
        CHECK,
        (&about, "other", other_id.clone()),
        &[probe(EDIT, 0)],
        &[],
    );
    let found = CheckedEvent {
        runtime_id: other_id.clone(),
        ..focus_found(&about, "other")
    };
    listening.checked(CHECK, found);
    let told = Expected {
        element: ReaderTold::Element {
            token: token(2),
            runtime_id: other_id,
        },
        ..focus_told(&about, KEY, 2, none_kept())
    };
    assert_eq!(listening.did(), [event(told)]);

    let again = listening.uia(EventKind::UiaFocus, "again");
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    listening.check(CHECK, (&again, "again"), &[probe(EDIT, 0)], &[root(0)]);
    let found = CheckedEvent {
        kept: vec![(root(0), Ok(true))],
        ..focus_found(&again, "again")
    };
    listening.checked(CHECK, found);
    let kept = ReaderKept::from_iter([(token(0), Ok(true))]);
    assert_eq!(listening.did(), [event(focus_told(&again, KEY, 3, kept))]);

    let last = listening.uia(EventKind::UiaFocus, "last");
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    let both = [root(0), root(3)];
    listening.check(CHECK, (&last, "last"), &[probe(EDIT, 0)], &both);
    let found = CheckedEvent {
        kept: vec![(root(0), Ok(true)), (root(3), Ok(false))],
        ..focus_found(&last, "last")
    };
    listening.checked(CHECK, found);
    let kept = ReaderKept::from_iter([(token(0), Ok(true)), (token(3), Ok(false))]);
    assert_eq!(listening.did(), [event(focus_told(&last, KEY, 4, kept))]);
}

/// An element whose own check answered that it has no keyboard focus, which
/// Core takes as no focus, so never as its last queued focus, is not lent to
/// the check of a later event with its runtime id, which so makes no call on
/// it. The later event, of the same element too, is checked and told by its
/// own answer. One whose check failed, or read no focus, is lent.
#[test]
fn an_element_without_the_keyboard_focus_is_not_read_for_a_later_repeat() {
    let mut listening = focused();
    let answers = [
        Some(Ok(false)),
        Some(Err(NoAnswer::Gone)),
        None,
        Some(Ok(true)),
    ];
    // The one of `focused` had the focus.
    let mut lent = vec![root(0)];
    for (number, answer) in (1..).zip(answers) {
        let about = listening.uia(EventKind::UiaFocus, "again");
        assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
        listening.check(CHECK, (&about, "again"), &[probe(EDIT, 0)], &lent);
        let found = CheckedEvent {
            keyboard_focus: answer,
            ..focus_found(&about, "again")
        };
        listening.checked(CHECK, found);
        let told = Expected {
            checked: ReaderChecked {
                probe: Some(probe(EDIT, 0)),
                keyboard_focus: answer,
                kept: none_kept(),
                worked: job_worked(),
            },
            ..focus_told(&about, KEY, number, none_kept())
        };
        assert_eq!(listening.did(), [event(told)]);
        if answer != Some(Ok(false)) {
            lent.push(root(number));
        }
    }
    let last = listening.uia(EventKind::UiaFocus, "last");
    assert_eq!(listening.did(), [Did::Gave(CHECK, Given::Check)]);
    let lent = [root(0), root(2), root(3), root(4)];
    listening.check(CHECK, (&last, "last"), &[probe(EDIT, 0)], &lent);
    // Core can still name it, and its release is as any other's.
    listening.checked(CHECK, focus_found(&last, "last"));
    let told = focus_told(&last, KEY, 5, none_kept());
    assert_eq!(listening.did(), [event(told)]);
    let held = [root(0), root(2), root(3), root(4), root(5)];
    listening.hold(7, &held);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Release(0, 1))]);
    listening.release(READING, (0, 1));
}

/// The first one's check runs as the second arrives: the second's check is
/// lent the first one's element, kept once the first is told, though it
/// was heard before.
#[test]
fn a_repeated_focus_sees_the_element_of_the_one_before() {
    let mut listening = Listening::started(&[]);
    let first = listening.uia(EventKind::UiaFocus, "first");
    assert_eq!(listening.did(), first_event(KEY));
    let second = listening.uia(EventKind::UiaFocus, "second");
    assert_eq!(listening.did(), []);
    listening.check(CHECK, (&first, "first"), &[], &[]);
    listening.checked(CHECK, focus_found(&first, "first"));
    let told = focus_told(&first, KEY, 0, none_kept());
    assert_eq!(
        listening.did(),
        [event(told), Did::Gave(CHECK, Given::Check)]
    );
    // Its probes are those of the moment it was heard, before the first's
    // answer; what it is lent is what the root keeps as it is given.
    listening.check(CHECK, (&second, "second"), &[], &[root(0)]);
    let found = CheckedEvent {
        kept: vec![(root(0), Ok(true))],
        ..focus_found(&second, "second")
    };
    listening.checked(CHECK, found);
    let kept = ReaderKept::from_iter([(token(0), Ok(true))]);
    assert_eq!(listening.did(), [event(focus_told(&second, KEY, 1, kept))]);
}

#[test]
fn elements_are_released_once_core_names_them_no_more() {
    let mut listening = focused();
    // Its messages were the process and the event.
    listening.hold(1, &[]);
    assert_eq!(listening.did(), []);
    listening.hold(2, &[root(0)]);
    assert_eq!(listening.did(), []);
    listening.hold(2, &[]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Release(0, 1))]);
    listening.release(READING, (0, 1));
    assert_eq!(listening.did(), []);
}

/// A foreground stop abandons the reading worker to its call; the element
/// the root keeps is lent to the worker that replaces it, and the abandoned
/// worker's late answer ends it.
#[test]
fn a_foreground_stop_loses_no_element_the_root_keeps() {
    let mut listening = focused();
    listening.steps(2, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(READING, Given::Steps(2))]);
    let mut late = listening.steps_job(READING, 2, &[root(0)]);
    listening.cancel(2, CancelReason::ForegroundStop);
    assert_eq!(
        listening.did(),
        [Did::Started(NEXT), Did::Abandoned(READING)]
    );
    listening.steps(3, vec![read(&token(0))]);
    assert_eq!(listening.did(), [Did::Gave(NEXT, Given::Steps(3))]);
    let mut run = listening.steps_job(NEXT, 3, &[root(0)]);
    let done = read_by(&mut run, NEXT, 0);
    listening.ran(NEXT, run);
    assert_eq!(listening.did(), [results(3, vec![done])]);
    read_by(&mut late, READING, 0);
    listening.ran(READING, late);
    assert_eq!(
        listening.did(),
        [
            Did::Ended(READING),
            Did::Logged("an abandoned worker's answer")
        ]
    );
}
