//! The edit field's caret job (`features/editable_text.rs`), run whole: each
//! way it ends, as NVDA's `_caretMovementScriptHelper` and
//! `_caretScriptPostMovedHelper` end (`editableText.py` 165 to 192).

use verbatim_model::TextUnit;
use verbatim_model::WindowHandle;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Done, Missing, Results, StepOutcome, Waited};
use verbatim_model::peer::window::TellWindow;
use verbatim_model::peer::{AbortedBy, Checked, Outcome, Tell, fixtures};
use verbatim_model::request::{Probe, ProviderAnswer};

use super::Did;
use super::settings::{caret, line};
use super::{APP, Rig, says, unheld};
use crate::Input;
use crate::commands::{Pressed, Resolved, SayAllAtPress};
use crate::features::editable_text;

/// Down pressed in the focused edit field, whose job has asked where the
/// caret is; the listener's follow.
fn pressed() -> Rig {
    let mut rig = Rig::new();
    rig.listening();
    rig.up(APP);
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

/// The caret and its line answered: the key goes, and the wait is asked.
fn waiting() -> Rig {
    let mut rig = pressed();
    let sent = ["keys held 1", "ask 40 WaitForCaret Caret ReadText"];
    assert_eq!(
        rig.answer(
            APP,
            Outcome::Result(Results {
                steps: vec![caret(), line("alpha")],
            }),
        ),
        sent
    );
    rig
}

#[test]
fn a_caret_that_moved_says_the_new_line() {
    let mut rig = waiting();
    let moved = StepOutcome::Done(Done::WaitForCaret(Waited::Effect));
    assert_eq!(
        rig.answer(
            APP,
            Outcome::Result(Results {
                steps: vec![moved, caret(), line("beta")],
            }),
        ),
        ["say beta"]
    );
    assert_eq!(rig.decided(), [""; 0]);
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
    assert_eq!(
        rig.answer(APP, Outcome::Result(Results { steps })),
        ["keys held 1"]
    );
    assert_eq!(
        rig.decided(),
        ["gave up caret after waiting: GaveUp(Step(NotThere))"]
    );
    assert!(rig.idle());
}

/// A command or a focus that arrives while the caret is awaited ends the
/// wait, as `_hasCaretMoved` returns on `isScriptWaiting()` or a pending
/// focus (`editableText.py` 95 to 98), and the key's line is not said.
#[test]
fn a_command_or_focus_during_the_wait_leaves_the_key_silent() {
    type Arrives = fn(&mut Rig) -> Did;
    let arrivals: [(Arrives, AbortedBy, &[&str]); 2] = [
        (
            |rig| unheld(rig, says("command")),
            AbortedBy::Command,
            &["say command", "cancel 40 Withdrawn"],
        ),
        (
            |rig| rig.tell(EventKind::UiaFocus, 1),
            AbortedBy::Focus,
            &["ask Listener Read Ancestors", "cancel 40 Withdrawn"],
        ),
    ];
    for (arrives, by, did) in arrivals {
        let mut rig = waiting();
        let watch = rig.last(APP);
        assert_eq!(arrives(&mut rig), did, "{by:?}");
        let aborted = format!("aborted {} by {by:?}", watch.0.get());
        let gave_up = format!("gave up caret after waiting: GaveUp(Key(Ended({by:?})))");
        assert_eq!(rig.decided(), [aborted, gave_up], "{by:?}");
    }
}

/// Sequences A and A2: a UI Automation focus that is not native, told while
/// the caret is awaited, is dropped as it arrives, so the wait goes on and
/// the key's line is said, as NVDA never queues it (`UIAHandler/__init__.py`
/// 887): its window's class decides nothing and its probe found no
/// provider, or it has no found window.
#[test]
fn a_ui_automation_focus_that_is_not_native_leaves_the_wait_running() {
    let undecided = || fixtures::window_of_class(9, "Undecided");
    for window in [undecided(), TellWindow::NoWindow, TellWindow::Failed] {
        let mut rig = waiting();
        let name = format!("{window:?}");
        // The listener's check makes no probe of a window it did not find.
        let found = matches!(window, TellWindow::Found(_));
        let probe = found.then_some(Probe {
            window: WindowHandle(9),
            thread: 41,
            answer: ProviderAnswer::NoProvider,
            began_us: rig.now.0,
        });
        let checked = Checked {
            probe,
            keyboard_focus: None,
            kept: std::iter::empty().collect(),
        };
        let tell = Tell {
            window,
            checked: Some(checked),
            ..fixtures::tell(EventKind::UiaFocus, 7)
        };
        rig.heard(tell).nothing();
        let moved = StepOutcome::Done(Done::WaitForCaret(Waited::Effect));
        assert_eq!(
            rig.answer(
                APP,
                Outcome::Result(Results {
                    steps: vec![moved, caret(), line("beta")],
                }),
            ),
            ["say beta"],
            "{name}"
        );
        assert_eq!(rig.decided(), [""; 0], "{name}");
    }
}

/// A wait the application cannot answer ends the job, the key already sent.
#[test]
fn a_wait_the_application_cannot_answer_says_nothing() {
    let mut rig = waiting();
    rig.answer(APP, Outcome::NotThere).nothing();
    let why = "gave up caret after waiting: GaveUp(Key(Unanswered(NotThere)))";
    assert_eq!(rig.decided(), [why]);
    assert!(rig.idle());
}
