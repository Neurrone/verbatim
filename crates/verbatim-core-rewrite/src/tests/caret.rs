//! The edit field's caret job (`features/editable_text.rs`), run whole: each
//! way it ends, as NVDA's `_caretMovementScriptHelper` and
//! `_caretScriptPostMovedHelper` end (`editableText.py` 165 to 192).

use std::time::Duration;
use verbatim_model::TextUnit;
use verbatim_model::event_kind::EventKind;

use verbatim_protocol::peer::batch::{Done, Missing, Order, Results, StepOutcome, StepRefusal};

use verbatim_model::objects::ProviderAnswer;
use verbatim_protocol::peer::{AppFailure, Failure, NoAnswer, Outcome, Tell, fixtures};

use super::settings::{caret, line};
use super::{APP, Rig, says, unheld};
use crate::Input;
use crate::commands::{Pressed, Resolved, SayAllAtPress};
use crate::features::editable_text;

/// Down pressed in the focused edit field, whose job has asked where the
/// caret is; the listener's follow.
fn pressed() -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    rig.goes_to(&[1]);
    rig.focus_app();
    let job = rig.read(|core| {
        let on = core.focus().node().expect("a focus");
        let press = Pressed::stamped(&editable_text::COMMANDS[0], SayAllAtPress::NotRunning);
        editable_text::Job::of(on, TextUnit::Line, press)
    });
    let key = super::keys::held(1, rig.now);
    assert_eq!(
        rig.step(Input::Pressed(key, Resolved::Runs(job.into()))),
        ["ask 40 Caret ReadText"]
    );
    rig
}

/// One pass's read: the caret, where its selection's ends lie against the
/// read before the key, and its line.
pub(super) const PASS: &str = "ask 40 Caret ComparePoints ComparePoints ReadText";

/// The caret and its line answered: the key goes, and the first pass's read
/// is asked.
fn waiting() -> Rig {
    let mut rig = pressed();
    assert_eq!(
        rig.answer(APP, super::answered(vec![caret(), line("alpha")])),
        ["keys held 1", PASS]
    );
    rig
}

/// A pass's answer: the selection's start and end against the read before
/// the key, and the caret's line.
fn pass(start: Order, end: Order, text: &str) -> Outcome<Results> {
    let compared = |order| StepOutcome::Done(Done::ComparePoints(order));
    super::answered(vec![caret(), compared(start), compared(end), line(text)])
}

/// A pass that found the caret moved to the line "beta".
pub(super) fn moved() -> Outcome<Results> {
    pass(Order::After, Order::After, "beta")
}

/// A pass that found nothing changed.
fn unmoved() -> Outcome<Results> {
    pass(Order::Same, Order::Same, "alpha")
}

/// `_hasCaretMoved` returns at a moved bookmark (127 to 137), and
/// `_caretScriptPostMovedHelper` reads the unit at that caret and says it.
#[test]
fn a_caret_that_moved_says_the_new_line() {
    let mut rig = waiting();
    assert_eq!(
        rig.answer(APP, pass(Order::After, Order::After, "beta")),
        ["ask 40 ReadText"]
    );
    assert_eq!(
        rig.answer(APP, super::answered(vec![line("beta")])),
        ["say beta"]
    );
    assert_eq!(rig.decided(), [""; 0]);
    assert!(rig.idle());
}

/// Each kind of evidence ends the wait alone: the caret's move, the
/// selection's far end, and the characters beside the caret, which a line
/// that changed elsewhere does not change (`docs/parity/text.md`).
#[test]
fn each_kind_of_evidence_ends_the_wait() {
    for (answer, ends) in [
        (pass(Order::After, Order::Same, "alpha"), true),
        (pass(Order::Same, Order::After, "alpha"), true),
        (pass(Order::Same, Order::Same, "xalpha"), true),
        (pass(Order::Same, Order::Same, "alphax"), false),
    ] {
        let mut rig = waiting();
        let name = format!("{answer:?}");
        let then: &[&str] = if ends { &["ask 40 ReadText"] } else { &[PASS] };
        assert_eq!(rig.answer(APP, answer), then, "{name}");
    }
}

/// A comparison that failed is no move, as NVDA's bookmark that raised
/// (`editableText.py` 127 to 137); one the provider refused, of two texts,
/// is.
#[test]
fn a_failed_comparison_is_no_move_and_a_refused_one_is() {
    let compared = |outcome| {
        super::answered(vec![
            caret(),
            outcome,
            StepOutcome::Done(Done::ComparePoints(Order::Same)),
            line("alpha"),
        ])
    };
    for (outcome, ends) in [
        (
            StepOutcome::Failed(Failure::Call(AppFailure::TimedOut)),
            false,
        ),
        (StepOutcome::Refused(StepRefusal::OutsideText), true),
    ] {
        let mut rig = waiting();
        let name = format!("{outcome:?}");
        let then: &[&str] = if ends { &["ask 40 ReadText"] } else { &[PASS] };
        assert_eq!(rig.answer(APP, compared(outcome)), then, "{name}");
    }
}

/// The loop's bound (`editableText.py` 141 to 162): three passes at once,
/// then a pass after each 10 ms sleep, until the timeout of 100 ms has
/// passed; the last read's line is then said.
#[test]
fn a_caret_that_never_moves_is_read_until_the_timeout_and_its_line_said() {
    let mut rig = waiting();
    let mut passes = 1;
    let began = rig.now;
    loop {
        let did = rig.answer(APP, unmoved());
        if did == [PASS] {
            passes += 1;
            continue;
        }
        if did == ["ask 40 ReadText"] {
            break;
        }
        did.nothing();
        assert_eq!(rig.pass(Duration::from_millis(10)), [PASS]);
        passes += 1;
    }
    assert_eq!(passes, 14);
    assert_eq!(rig.now.since(began), Ok(100_000));
    assert_eq!(
        rig.answer(APP, super::answered(vec![line("alpha")])),
        ["say alpha"]
    );
    assert!(rig.idle());
}

/// A read that finds the element gone or the user away finds nothing, and
/// the next pass reads again (121 to 126); a read the application cannot
/// answer ends the wait with nothing said.
#[test]
fn a_pass_that_finds_nothing_goes_on_and_one_unanswered_ends_the_wait() {
    let mut rig = waiting();
    assert_eq!(rig.answer(APP, Outcome::NotThere), [PASS]);
    rig.answer(APP, Outcome::NotResponding).nothing();
    let why = "gave up caret after waiting: GaveUp(Key(Unanswered(NotResponding)))";
    assert_eq!(rig.decided(), [why]);
    assert!(rig.idle());
}

/// `_caretMovementScriptHelper` (182 to 185): the key goes as the job ends,
/// and nothing is said.
#[test]
fn a_caret_that_cannot_be_read_sends_the_key_and_says_nothing() {
    let mut rig = pressed();
    // The edit field is gone, so neither its caret nor its line is there.
    let gone = || StepOutcome::NotThere(Missing::Object);
    let steps = vec![gone(), gone()];
    assert_eq!(rig.answer(APP, super::answered(steps)), ["keys held 1"]);
    assert_eq!(
        rig.decided(),
        ["gave up caret after waiting: GaveUp(Step(NotThere))"]
    );
    assert!(rig.idle());
}

/// A command that joins while a pass's read is out ends the wait at once,
/// as the next pass would on `isScriptWaiting()` (`editableText.py` 95 to
/// 96), and the key's line is not said.
#[test]
fn a_command_during_a_passs_read_ends_the_wait_silently() {
    let mut rig = waiting();
    let read = rig.last(APP);
    assert_eq!(
        unheld(&mut rig, says("command")),
        ["say command", "cancel 40 Withdrawn"]
    );
    let aborted = format!("aborted {}", read.0.get());
    let gave_up = "gave up caret after waiting: GaveUp(Key(Withdrawn))";
    assert_eq!(rig.decided(), [aborted.as_str(), gave_up]);
    assert!(rig.idle());
}

/// Four passes that found nothing, the last followed by the first sleep.
fn sleeping() -> Rig {
    let mut rig = waiting();
    for _ in 0..3 {
        assert_eq!(rig.answer(APP, unmoved()), [PASS]);
    }
    rig.answer(APP, unmoved()).nothing();
    rig
}

/// A command that joins during a sleep is seen at the next pass, which ends
/// the wait, and `_caretScriptPostMovedHelper` says nothing as it waits
/// (166 to 167).
#[test]
fn a_command_during_a_sleep_ends_the_wait_at_the_next_pass() {
    let mut rig = sleeping();
    unheld(&mut rig, says("command")).nothing();
    assert_eq!(rig.pass(Duration::from_millis(10)), ["say command"]);
    assert_eq!(rig.decided(), [""; 0]);
    assert!(rig.idle());
}

/// A focus that joins while a pass's read is out leaves the read; the next
/// pass sees it waiting and ends the wait as a move with no caret
/// (`editableText.py` 97 to 98), so the caret is read again and its line
/// said before the focus runs.
#[test]
fn a_focus_during_the_wait_is_seen_at_the_next_pass_and_the_line_said() {
    let mut rig = waiting();
    rig.tell(EventKind::UiaFocus, 1).nothing();
    assert_eq!(rig.answer(APP, unmoved()), ["ask 40 Caret"]);
    assert_eq!(
        rig.answer(APP, super::answered(vec![caret()])),
        ["ask 40 ReadText"]
    );
    assert_eq!(
        rig.answer(APP, super::answered(vec![line("beta")])),
        ["say beta", "ask Listener Read Ancestors"]
    );
}

/// A desktop switch drained in a pass ends the wait, and nothing is said of
/// the key (Dickson, 2026-12-09): only the switch's own job speaks, next.
#[test]
fn a_desktop_switch_drained_in_a_pass_ends_the_wait_silently() {
    let mut rig = waiting();
    rig.heard(super::drain::switch()).nothing();
    let read = super::drain::reads(&[9]);
    assert_eq!(rig.answer(APP, unmoved()), [read]);
    let switched = super::drain::accepts(&mut rig, &[9]);
    assert_eq!(switched, ["stop all speech", "say SecureDesktop"]);
    assert_eq!(rig.decided(), [""; 0]);
    assert!(rig.idle());
}

/// A caret event waiting within 60 ms of the key ends the wait as a move,
/// read after the test (`editableText.py` 104 to 111); one waiting later is
/// left to the reads.
#[test]
fn a_caret_event_counts_only_within_60_ms() {
    for (late, then) in [
        (Duration::ZERO, "ask 40 Caret"),
        (Duration::from_millis(61), PASS),
    ] {
        let mut rig = waiting();
        rig.tell(EventKind::UiaTextSelectionChanged, 1).nothing();
        rig.pass(late).nothing();
        assert_eq!(rig.answer(APP, unmoved()), [then], "{late:?}");
    }
}

/// Sequences A and A2: a UI Automation focus that is not native, told while
/// the caret is awaited, is dropped as it arrives, so the wait goes on, as
/// NVDA never queues it (`UIAHandler/__init__.py` 887): its window's class
/// decides nothing and its probe found no provider, or it has no found
/// window.
#[test]
fn a_ui_automation_focus_that_is_not_native_leaves_the_wait_running() {
    let undecided = || Ok(Some(fixtures::window_of_class(9, "Undecided")));
    for window in [
        undecided(),
        Ok(None),
        Err(NoAnswer::Failed(AppFailure::TimedOut)),
    ] {
        let mut rig = waiting();
        let name = format!("{window:?}");
        // The listener's check makes no probe of a window it did not find.
        let found = matches!(window, Ok(Some(_)));
        let probe = found.then(|| super::probe(9, ProviderAnswer::NoProvider, rig.now.0));
        let tell = Tell {
            window,
            checked: Some(super::checked(probe)),
            ..fixtures::tell(EventKind::UiaFocus, 7)
        };
        rig.heard(tell).nothing();
        // It is refused as not native, on the tell's own trace.
        assert_eq!(rig.decided(), ["refused NotNative"], "{name}");
        assert_eq!(rig.answer(APP, unmoved()), [PASS], "{name}");
    }
}

/// A caret key's wait keeps idle back through its sleeps and its passes,
/// since its job is the queue's front and no outpost holds a wait: the
/// round starts once the job has ended (`docs/design/jobs-and-pump.md`,
/// "What the outpost's watch takes in and gives out, mapped").
#[test]
fn a_caret_wait_keeps_idle_back_through_its_sleeps_and_passes() {
    let mut rig = sleeping();
    let (input, answers) = super::control::await_idle(None, Duration::from_secs(60));
    rig.step(input).nothing();
    assert_eq!(rig.pass(Duration::from_millis(10)), [PASS]);
    assert_eq!(rig.answer(APP, moved()), ["ask 40 ReadText"]);
    assert_eq!(super::control::answered(&answers), None);
    let said = rig.answer(APP, super::answered(vec![line("beta")]));
    let round = ["say beta", "ask Listener Barrier", "ask 40 Barrier"];
    assert_eq!(said, round);
    assert_eq!(super::control::answered(&answers), None);
}

/// Control pressed during the caret key's wait queues its cut, which is no
/// command, so the pass goes on and the key's line is said after it
/// (`docs/design/live-focus.md`, section 6.6; NVDA's `isScriptWaiting` counts
/// scripts only).
#[test]
fn control_pressed_during_the_wait_queues_a_cut_and_ends_nothing() {
    let mut rig = waiting();
    let control = crate::Press::new(
        verbatim_model::KeySeq::new(2),
        None,
        rig.now,
        crate::KeySpeech::Cancels,
        true,
    );
    let passes = Resolved::Refused(crate::commands::Refused::Passes);
    rig.step(Input::Pressed(control, passes)).nothing();
    assert_eq!(rig.answer(APP, moved()), ["ask 40 ReadText"]);
    let said = rig.answer(APP, super::answered(vec![line("beta")]));
    assert_eq!(said, ["say beta"]);
}
