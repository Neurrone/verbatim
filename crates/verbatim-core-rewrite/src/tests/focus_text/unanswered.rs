//! A focus whose program stops answering as the element of the focus's own
//! window is read: said at once without its text, and read by its caret keys
//! once the program answers.

use verbatim_model::{FocusTextKind, GestureId};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{Outcome, ReaderChecked, fixtures};

use super::{WITH_NO_TEXT, document, moved_on};
use crate::sim::found;
use crate::tests::APP;
use crate::tests::caret::{PASS, moved};
use crate::tests::inputs::{answered, control, finds, focus_tell, focuses, walk};
use crate::tests::rig::{Did, Rig};
use crate::tests::settings::{caret, line};
use crate::{Input, Peer};

/// The document committed as its program stopped answering.
fn stopped() -> Rig {
    let mut rig = moved_on();
    assert_eq!(rig.answer(APP, Outcome::NotResponding), WITH_NO_TEXT);
    rig.goes_to(&[1]);
    rig.decided();
    rig
}

/// Down is pressed, key `key`, held as the hook holds it by Core's view, and
/// bound as Core's shell binds it.
#[track_caller]
fn down(rig: &mut Rig, key: u16) -> Did {
    let held = crate::tests::keys::held_by_the_hook(rig, key);
    let gesture = GestureId::parse("kb:downarrow").expect("a gesture");
    let resolved = crate::commands::resolve(&rig.reducer.core(), &gesture);
    rig.step(Input::Pressed(held, resolved))
}

/// The committed focus's text, as the hook is told it.
fn text_kind(rig: &mut Rig) -> FocusTextKind {
    rig.read(|core| crate::features::focus_text(core))
}

/// NVDA sets its focus object before it reads any of its text
/// (`eventHandler.py` 386): so the control is the focus, its events told again
/// are repeats, and its caret keys are held. One pressed while the program
/// still does not answer goes to it unsaid, and the next, once it answers,
/// finds the control's node and says its line. The key after asks for no node.
#[test]
fn a_program_that_stops_answering_keeps_the_focus_and_its_caret_keys() {
    let mut rig = stopped();
    assert_eq!(text_kind(&mut rig), FocusTextKind::Field);
    let still = ReaderChecked {
        kept: [(fixtures::sent(1, 1), Ok(true))].into_iter().collect(),
        ..fixtures::checked()
    };
    rig.heard(focus_tell(1, 1, Some(still))).nothing();
    assert_eq!(rig.decided(), ["refused Repeat"]);

    assert_eq!(down(&mut rig, 1), ["ask 40 Read"]);
    let did = rig.answer(APP, Outcome::NotResponding);
    assert_eq!(did, ["keys held 1"]);

    assert_eq!(down(&mut rig, 2), ["ask 40 Read"]);
    let asked = ["ask 40 Follow", "ask 40 Caret ReadText"];
    assert_eq!(finds(&mut rig, 1, 1), asked);
    says_beta(&mut rig, "keys held 2");

    assert_eq!(down(&mut rig, 3), ["ask 40 Caret ReadText"]);
    says_beta(&mut rig, "keys held 3");
}

/// The caret key held as `sent` moves the caret to the line "beta".
#[track_caller]
fn says_beta(rig: &mut Rig, sent: &str) {
    let steps = vec![caret(), line("alpha")];
    assert_eq!(rig.answer(APP, answered(steps)), [sent, PASS]);
    assert_eq!(rig.answer(APP, moved()), ["ask 40 ReadText"]);
    let did = rig.answer(APP, answered(vec![line("beta")]));
    assert_eq!(did, ["say beta"]);
}

/// The next focus told is another control's, so a key pressed before it runs on
/// a focus that is gone: it goes unsaid and asks nothing.
#[test]
fn a_key_of_a_focus_left_since_asks_for_no_node() {
    let mut rig = stopped();
    let told = ["ask Listener Read Ancestors"];
    assert_eq!(focuses(&mut rig, 2, 1), told);
    down(&mut rig, 1).nothing();
    let steps = [
        StepOutcome::Done(Done::Read(control(2, 1))),
        StepOutcome::Done(walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted)),
    ];
    assert_eq!(rig.answer(Peer::Listener, answered(steps)), ["ask 40 Read"]);
    let did = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c2",
        "keys held 1",
    ];
    assert_eq!(finds(&mut rig, 2, 1), did);
}

/// A program that answers with another element than the focus's has none for
/// it: the key goes, and the hook holds no more of them.
#[test]
fn a_window_that_answers_another_element_ends_the_search() {
    let mut rig = stopped();
    assert_eq!(down(&mut rig, 1), ["ask 40 Read"]);
    assert_eq!(finds(&mut rig, 3, 1), ["keys held 1"]);
    assert_eq!(text_kind(&mut rig), FocusTextKind::None);
}

/// A focus whose nearest ancestor is in the same window has no window of its
/// own, so that window's element is not asked for.
#[test]
fn a_focus_inside_a_larger_window_asks_for_no_window_element() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let steps = [
        StepOutcome::Done(Done::Read(document())),
        StepOutcome::Done(walk(vec![control(5, 1)], ReaderCrossingWalkEnd::Exhausted)),
    ];
    assert_eq!(rig.answer(Peer::Listener, answered(steps)), ["ask 40 Read"]);
    let other = [StepOutcome::Done(Done::Read(found(3, 1)))];
    let did = rig.answer(APP, answered(other));
    assert_eq!(did, WITH_NO_TEXT);
}
