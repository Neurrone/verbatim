//! What happens while a dialog's text is read, its focus committed already:
//! NVDA sets the focus before the events of the dialogs entered, and reads a
//! dialog's text inside its event (`eventHandler.py` 386 to 419).

use verbatim_model::{HANDLING_DEADLINE, KeySeq, Role};
use verbatim_protocol::peer::walk_answers::{PauseWhy, ReaderCrossingWalkEnd, ReaderTreeEnd};

use super::{
    APP, COMMITS, Did, Peer, PropertyId, PropertyValue, Rig, child, commits_ancestry, control,
    control_of, done, focuses, from_window, has, identified, inputs, names, only_named, part,
    paused,
};
use crate::commands::Resolved;
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::machinery::reducer::CHECK;
use crate::{Input, probe};

/// The request of an edit field's text on its focus.
const FOCUS_TEXT: &str = inputs::FOCUS_TEXT;

/// The pane 1 focused.
fn on_a_pane() -> Rig {
    let pane = control(1, Role::Pane, "Pane", None);
    commits_ancestry(pane, Vec::new(), "c1").0
}

/// The focus moved from the pane 1 to the edit field 5, entering `dialogs`,
/// nearest first: the commit, then the outermost dialog's text asked for.
#[track_caller]
fn enters(rig: &mut Rig, dialogs: &[u64]) {
    enters_in(rig, 1, dialogs);
}

/// The same, the dialogs being in window `window`.
#[track_caller]
fn enters_in(rig: &mut Rig, window: u64, dialogs: &[u64]) {
    assert_eq!(focuses(rig, 5, 1), ["ask Listener Read Ancestors"]);
    let named = |number: &u64| {
        let given = [
            has(PropertyId::Role, PropertyValue::Role(Role::Dialog)),
            has(PropertyId::IsContent, PropertyValue::Flag(true)),
        ];
        identified(*number, window, control_of(*number, given))
    };
    let field = control(5, Role::EditableText, "Edit", Some(true));
    let steps = [
        super::Done::Read(field),
        inputs::walk(
            dialogs.iter().map(named).collect(),
            ReaderCrossingWalkEnd::Before(0),
        ),
    ];
    assert_eq!(rig.answer(Peer::Listener, done(steps)), ["ask 40 Read"]);
    assert_eq!(inputs::finds(rig, 5, 1), COMMITS);
}

/// Dialog `number`, read from its window, has the one text `name`.
#[track_caller]
fn one_text(rig: &mut Rig, number: u64, name: &str) -> Did {
    let nodes = vec![child(6, Role::StaticText, &[], None)];
    let walked = from_window(number, part(nodes, ReaderTreeEnd::Done));
    assert_eq!(rig.answer(APP, walked), ["ask 40 Read"]);
    assert_eq!(rig.answer(APP, names(&[name])), ["ask 40 Read ReadRange"]);
    rig.answer(APP, only_named(1))
}

/// A caret key pressed while the text is read is held for the new focus, an
/// edit field, where the old one, a pane, held none. Its command runs once the
/// focus is said, and the dialog and the focus are said as of before the key,
/// so that a key that cuts silences both.
#[test]
fn a_key_pressed_while_a_dialogs_text_is_read_acts_on_the_new_focus() {
    let mut rig = on_a_pane();
    enters(&mut rig, &[4]);
    let key = crate::tests::keys::held_by_the_hook(&rig, 1);
    let command = probe::Job::new("command", |mut cx: crate::Cx| async move {
        cx.say("the command");
        Ok(())
    });
    rig.step(Input::Pressed(key, Resolved::Runs(command.into())))
        .nothing();
    let did = one_text(&mut rig, 4, "Saving");
    assert_eq!(did, ["say c4 Dialog Saving", FOCUS_TEXT]);
    assert_eq!(rig.latest_key, KeySeq::NONE_YET);
    let did = inputs::text_read(&mut rig, "alpha");
    let after = [
        "say c5 EditableText alpha",
        "say the command",
        "keys held 1",
    ];
    assert_eq!(did, after);
}

/// A focus told while the text is read waits its turn: the dialog and the
/// focus are each said once, in order, and the new focus's commit then drops as stale
/// the speech of the focus left. The dialog's, which never had the focus, is heard
/// (`eventHandler.py` 211).
#[test]
fn a_newer_focus_while_a_dialogs_text_is_read_is_said_after_it_and_keeps_the_dialogs_speech() {
    let mut rig = on_a_pane();
    enters(&mut rig, &[4]);
    focuses(&mut rig, 7, 1).nothing();
    let did = one_text(&mut rig, 4, "Saving");
    assert_eq!(did, ["say c4 Dialog Saving", FOCUS_TEXT]);
    let did = inputs::text_read(&mut rig, "alpha");
    let next = ["say c5 EditableText alpha", "ask Listener Read Ancestors"];
    assert_eq!(did, next);
    let read = inputs::hears(&mut rig, 7, 1, &[], ReaderCrossingWalkEnd::Before(2));
    assert_eq!(read, ["ask 40 Read"]);
    let did = inputs::finds(&mut rig, 7, 1);
    assert_eq!(
        did,
        [
            "ask 40 Follow",
            "drop stale 3",
            "say c7",
            "cancel 40 Withdrawn"
        ]
    );
}

/// Nor does a slow read of that text give way to it at a check, though the dialog's
/// window is not in use: the focus is committed, so no focus is lost by the wait.
#[test]
fn a_dialogs_slow_text_does_not_give_way_to_a_newer_focus() {
    let mut rig = on_a_pane();
    rig.goes_to(&[1]);
    enters_in(&mut rig, 2, &[4]);
    rig.pass(PUMP_MAX_DELAY).nothing();
    focuses(&mut rig, 7, 1).nothing();
    assert_eq!(rig.pass(CHECK), [""; 0]);
}

/// Each dialog's text is read as that dialog is said, the outer first.
#[test]
fn an_outer_dialog_is_said_before_an_inner_ones_text_is_read() {
    let mut rig = on_a_pane();
    enters(&mut rig, &[4, 3]);
    let did = one_text(&mut rig, 3, "Outer");
    assert_eq!(did, ["say c3 Dialog Outer", "ask 40 Read Subtree"]);
    let did = one_text(&mut rig, 4, "Inner");
    assert_eq!(did, ["say c4 Dialog Inner", FOCUS_TEXT]);
}

/// However many dialogs give children without end, their texts take the
/// job's time once: each is said without its text, and the focus still has
/// time for its own.
#[test]
fn endless_dialogs_take_the_jobs_time_once_and_the_focus_is_said() {
    let mut rig = on_a_pane();
    enters(&mut rig, &[4, 3]);
    let nodes = vec![child(6, Role::StaticText, &[], None)];
    let first = part(nodes, paused(PauseWhy::Budget));
    assert_eq!(rig.answer(APP, from_window(3, first)), ["ask 40 Resume"]);
    let did = rig.pass(HANDLING_DEADLINE + CHECK);
    let said = [
        "say c3 Dialog",
        "say c4 Dialog",
        FOCUS_TEXT,
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, said);
    let late = ["no dialog text Unread(Unanswered(NotResponding))"];
    assert_eq!(rig.decided(), late);
    rig.pass(HANDLING_DEADLINE / 2).nothing();
    let did = inputs::text_read(&mut rig, "alpha");
    assert_eq!(did, ["say c5 EditableText alpha"]);
}

/// A dialog's text read just before the job's time ran out: the dialog is
/// said with it, and an edit field in it has 11 seconds of its own for its
/// text, without which nothing of it would be said.
#[test]
fn a_dialogs_text_read_late_leaves_the_focus_time_for_its_own() {
    let mut rig = on_a_pane();
    enters(&mut rig, &[4]);
    rig.pass(HANDLING_DEADLINE * 9 / 10).nothing();
    let did = one_text(&mut rig, 4, "Saving");
    assert_eq!(did, ["say c4 Dialog Saving", FOCUS_TEXT]);
    rig.pass(HANDLING_DEADLINE * 9 / 10).nothing();
    let did = inputs::text_read(&mut rig, "alpha");
    assert_eq!(did, ["say c5 EditableText alpha"]);
}

/// A window that answers neither the dialog's text nor the edit field's: the
/// dialog is said and the field is not, as NVDA says nothing of an object whose
/// text raises, its name and role included, which it speaks only once the
/// text is read (`speech/speech.py` 850 to 934).
#[test]
fn a_field_whose_own_text_is_not_answered_either_is_not_said() {
    let mut rig = on_a_pane();
    enters(&mut rig, &[4]);
    let did = rig.pass(HANDLING_DEADLINE + CHECK);
    assert_eq!(did, ["say c4 Dialog", FOCUS_TEXT, "cancel 40 Withdrawn"]);
    let late = ["no dialog text Unread(Unanswered(NotResponding))"];
    assert_eq!(rig.decided(), late);
    let did = rig.pass(HANDLING_DEADLINE + CHECK);
    assert_eq!(did, ["cancel 40 Withdrawn"]);
}

/// A handler of the outer dialog that moves the focus ends the rest: the inner
/// dialog's text is never read, nor the inner dialog or the old focus said.
#[test]
fn a_focus_executed_as_a_dialog_is_said_leaves_the_next_ones_text_unread() {
    let mut rig = on_a_pane();
    probe::script([crate::tests::pump::REFOCUSES]);
    enters(&mut rig, &[4, 3]);
    assert_eq!(
        one_text(&mut rig, 3, "Outer"),
        ["say c3 Dialog Outer", "ask 40 Read"]
    );
    let found = crate::tests::pump::found_104(&mut rig);
    assert_eq!(found, ["ask 40 Read Ancestors"]);
    let end = ReaderCrossingWalkEnd::Before(0);
    let did = crate::tests::pump::executes(&mut rig, 9, &[], end);
    assert_eq!(did, ["ask 40 Follow", "say c9", "cancel 40 Withdrawn"]);
}

/// The reader ends while the text is read: the dialog is said without its
/// text, and the focus is attached again at the new one with nothing said
/// twice.
#[test]
fn a_reader_that_ends_while_a_dialogs_text_is_read_costs_the_text() {
    let mut rig = super::enters_a_dialog();
    let ended = rig.step(Input::PipeEnded(rig.generation(APP)));
    assert_eq!(ended, ["close gone", "say c5 Button"]);
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
    assert_eq!(super::description(&mut rig), None);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    assert_eq!(inputs::refinds(&mut rig, 5, 1), ["ask 40 Follow"]);
    let costs = "no dialog text Unread(Unanswered(ReaderEnded))";
    assert!(rig.decided().iter().any(|decided| decided == costs));
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}
