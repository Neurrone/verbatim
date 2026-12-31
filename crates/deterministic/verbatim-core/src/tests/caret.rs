//! The edit field's caret job (`features/editable_text.rs`), run whole: each
//! way it ends, as NVDA's `_caretMovementScriptHelper` and
//! `_caretScriptPostMovedHelper` end (`editableText.py` 165 to 192).

use std::time::Duration;
use verbatim_model::{Format, FormatSet, Role, TextUnit};
use verbatim_protocol::peer::EventKind;

use verbatim_protocol::peer::batch::{
    Done, Missing, Order, Piece, Results, StepOutcome, StepRefusal, TextRun,
};

use verbatim_model::objects::ProviderAnswer;
use verbatim_protocol::peer::{AppFailure, Failure, Outcome, fixtures};
use verbatim_protocol::peer::{ListenerTell, NodeApi, PropertyReads, ReaderUiaFocusTell};

use super::APP;
use super::inputs::{focuses, says, unheld, utterance_ended};
use super::rig::{Did, Rig};
use super::settings::{caret, line, listed, spoken};
use crate::Input;
use crate::commands::{Pressed, Resolved, SayAllAtPress};
use crate::features::editable_text;
use crate::machinery::queue::last_focus::{CaretTarget, LastQueuedFocus, QueuedObject};
use crate::machinery::reducer::CHECK;
use crate::objects::behaviours::ClassRead;
use crate::sim::Key;

/// A focused edit field, control 1 in window 1, committed by a focus the
/// listener told, its speech spoken: its foreground steps wrote the
/// foreground object, so Core's view of the window in front holds its
/// caret keys.
pub(super) fn edit_field() -> Rig {
    edit_field_in(Rig::listening_with(&[APP]))
}

/// The same, in `rig`, whose listener and application are up.
pub(super) fn edit_field_in(rig: Rig) -> Rig {
    let read = super::behaviours::control(1, Role::Document, "RichEditD2DPT", Some(true));
    let (mut rig, _) = super::behaviours::commits_in(rig, read, Vec::new(), "c1 Document alpha");
    rig.goes_to(&[1]);
    rig.step(utterance_ended(1)).nothing();
    rig
}

/// Down pressed in the focused edit field, held as the hook holds it,
/// whose job has asked where the caret is.
fn pressed() -> Rig {
    pressed_in(edit_field())
}

/// The same in `rig`, whose edit field has the focus.
fn pressed_in(rig: Rig) -> Rig {
    pressed_by(rig, TextUnit::Line)
}

/// The same of the key that moves by `unit`.
fn pressed_by(mut rig: Rig, unit: TextUnit) -> Rig {
    let job = rig.read(move |core| {
        let on = core.focus().node().expect("a focus");
        let press = Pressed::stamped(&editable_text::COMMANDS[0], SayAllAtPress::NotRunning);
        editable_text::Job::of(&on, unit, press)
    });
    let key = super::keys::held_by_the_hook(&rig, 1);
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
    waiting_in(edit_field())
}

/// The same in `rig`, whose edit field has the focus.
fn waiting_in(rig: Rig) -> Rig {
    waiting_by(rig, TextUnit::Line)
}

/// The same of the key that moves by `unit`.
fn waiting_by(rig: Rig, unit: TextUnit) -> Rig {
    let mut rig = pressed_by(rig, unit);
    assert_eq!(
        rig.answer(APP, super::inputs::answered(vec![caret(), line("alpha")])),
        ["keys held 1", PASS]
    );
    rig
}

/// A pass's answer: the selection's start and end against the read before
/// the key, and the caret's line.
fn pass(start: Order, end: Order, text: &str) -> Outcome<Results> {
    let compared = |order| StepOutcome::Done(Done::ComparePoints(order));
    super::inputs::answered(vec![caret(), compared(start), compared(end), line(text)])
}

/// A pass that found the caret moved to the line "beta".
pub(super) fn moved() -> Outcome<Results> {
    pass(Order::After, Order::After, "beta")
}

/// What a key that moved the caret by `unit` onto `text` has said in `rig`,
/// whose edit field has the focus.
pub(super) fn moves_onto(rig: Rig, unit: TextUnit, text: &str) -> (Rig, Did) {
    let mut rig = waiting_by(rig, unit);
    assert_eq!(rig.answer(APP, moved()), ["ask 40 ReadTextWithFormatting"]);
    let said = rig.answer(APP, super::inputs::answered(vec![spoken(text)]));
    (rig, said)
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
        ["ask 40 ReadTextWithFormatting"]
    );
    assert_eq!(
        rig.answer(APP, super::inputs::answered(vec![spoken("beta")])),
        ["say beta"]
    );
    assert_eq!(
        rig.read.take(),
        Some(format!("Line {:?}", FormatSet::BY_DEFAULT))
    );
    assert_eq!(rig.decided(), [""; 0]);
    assert!(rig.idle());
}

/// A line whose controls and formatting could not be read is said whole: the
/// failure is of the run's formatting alone.
#[test]
fn a_line_whose_formatting_could_not_be_read_is_said() {
    let mut rig = waiting();
    let read = ["ask 40 ReadTextWithFormatting"];
    assert_eq!(rig.answer(APP, moved()), read);
    let run = |end, format| Piece::Run(TextRun { end, format });
    let line = listed(
        "beta gamma",
        vec![
            run(5, Ok(Format::default())),
            run(10, Err(AppFailure::Unreadable)),
        ],
    );
    let did = rig.answer(APP, super::inputs::answered(vec![line]));
    assert_eq!(did, ["say beta gamma"]);
}

/// A classic edit control's client object, an MSAA object read as node 20
/// in window 9, an editable text in an `Edit` window; an `IAccessible2`
/// object when `ia2`.
pub(super) fn classic_edit_read(ia2: bool) -> super::inputs::NodeRead {
    edit_read("Edit", ia2)
}

/// The same in a window of the real class `class`.
fn edit_read(class: &str, ia2: bool) -> super::inputs::NodeRead {
    use super::inputs::{addressed, control_of, has};
    use super::msaa::{WINDOW, client};
    use crate::sim::in_window_of;
    use verbatim_model::property::{PropertyId, PropertyValue};
    use verbatim_model::{State, StateSet};
    use verbatim_protocol::peer::{ReaderMsaaNodeRef, ReaderNodeRef};
    let values = control_of(
        20,
        [
            has(PropertyId::Role, PropertyValue::Role(Role::EditableText)),
            in_window_of(class),
            has(
                PropertyId::States,
                PropertyValue::States(StateSet::new().with(State::Focused)),
            ),
        ],
    );
    let mut object = addressed(fixtures::node_read(20, WINDOW, values), client(0));
    if ia2 {
        let sent = fixtures::sent(20, WINDOW);
        object.node = ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(sent));
    }
    object
}

/// A focused classic edit control, [`classic_edit_read`], its speech
/// spoken.
pub(super) fn classic_edit(ia2: bool) -> Rig {
    focused_edit("Edit", ia2)
}

/// The same in a window of the real class `class`.
fn focused_edit(class: &str, ia2: bool) -> Rig {
    focused_edit_in(Rig::listening_with(&[APP]), class, ia2)
}

/// The same in `rig`.
pub(super) fn focused_edit_in(mut rig: Rig, class: &str, ia2: bool) -> Rig {
    use super::msaa::{WINDOW, answers, client, drawn, msaa_focus, object_committed};
    use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
    assert_eq!(msaa_focus(&mut rig, client(0), class), ["ask 40 Read"]);
    drawn(&mut rig, 20, client(0));
    let read = vec![
        super::inputs::committed_read(edit_read(class, ia2)),
        super::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
    ];
    let did = answers(&mut rig, read);
    let did = super::inputs::with_text_read(&mut rig, did, "alpha");
    let text = if ia2 { "" } else { " alpha" };
    assert_eq!(did, object_committed(&format!("c20 EditableText{text}")));
    rig.goes_to(&[WINDOW]);
    rig.step(utterance_ended(1)).nothing();
    rig
}

/// An edit control whose window's class a rule has seen as `Edit` is read and
/// said as one, its text included.
#[test]
fn an_edit_control_of_a_renamed_class_is_an_edit_control() {
    use crate::objects::behaviours::Is;
    let mut rig = focused_edit("TEdit", false);
    let kept = rig.read(|core| {
        let kept = core.focus.ancestry_behaviours().into_iter().next();
        kept.map(|(_, kept)| kept.behaviours().has(Is::EditableText))
    });
    assert_eq!(kept, Some(true));
}

/// A classic edit control's caret key reads its MSAA object's text as an
/// element's is read:
/// its line before the key, the passes, and the line it moved to, said; one
/// that moved nothing in an empty control says "Blank" once the wait has
/// timed out.
#[test]
fn a_classic_edits_caret_key_reads_its_object_and_says_the_line() {
    for (passed, ends, said) in [(moved(), true, "say beta"), (unmoved(), false, "say Blank")] {
        let mut rig = classic_edit(false);
        let job = rig.read(|core| {
            let on = core.focus().node().expect("a focus");
            let press = Pressed::stamped(&editable_text::COMMANDS[0], SayAllAtPress::NotRunning);
            editable_text::Job::of(&on, TextUnit::Line, press)
        });
        let key = super::keys::held_by_the_hook(&rig, 1);
        assert_eq!(
            rig.step(Input::Pressed(key, Resolved::Runs(job.into()))),
            ["ask 40 Caret ReadText"]
        );
        let before = super::inputs::answered(vec![caret(), line("alpha")]);
        assert_eq!(rig.answer(APP, before), ["keys held 1", PASS]);
        if ends {
            assert_eq!(rig.answer(APP, passed), ["ask 40 ReadText"]);
        } else {
            loop {
                let did = rig.answer(APP, unmoved());
                if did == ["ask 40 ReadText"] {
                    break;
                }
                if did != [PASS] {
                    did.nothing();
                    assert_eq!(rig.pass(Duration::from_millis(10)), [PASS]);
                }
            }
        }
        let text = if ends { "beta" } else { "" };
        let read = super::inputs::answered(vec![line(text)]);
        assert_eq!(rig.answer(APP, read), [said]);
        assert!(rig.idle());
    }
}

/// A fresh read of the focus chooses its behaviours by the API its node was
/// read through, as a commit does, when no ancestry entry keeps them: an
/// `IAccessible2` object in an `Edit` window is no edit field (765).
#[test]
fn a_fresh_read_of_an_ia2_object_chooses_no_classic_edit() {
    use crate::machinery::object::uncorrected;
    use crate::machinery::what::On;
    use crate::objects::behaviours::Is;
    use verbatim_protocol::peer::batch::Done as Answered;
    for (ia2, said) in [(false, "say field"), (true, "say none")] {
        let mut rig = classic_edit(ia2);
        let probed = rig.probe(|mut cx| async move {
            let focus = cx.read(|core| core.focus().focus_handle());
            let focus = focus.expect("a focus is committed");
            let fresh = uncorrected(&mut cx, &On::Focus(focus)).await?;
            let (object, _) = fresh.expect("a fresh read");
            let field = object.chosen().has(Is::EditableText);
            cx.say(if field { "field" } else { "none" });
            Ok(())
        });
        assert_eq!(probed, ["ask 40 Read"]);
        let read = super::inputs::answered(vec![StepOutcome::Done(Answered::Read(
            classic_edit_read(ia2),
        ))]);
        assert_eq!(rig.answer(APP, read), [said], "IAccessible2 {ia2}");
    }
}

/// Each kind of evidence ends the wait alone: the caret's move, the
/// selection's far end, and the characters beside the caret, which a line
/// that changed elsewhere does not change (`docs/parity/text.md`, "What counts as a caret key's evidence").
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
        let then: &[&str] = if ends {
            &["ask 40 ReadTextWithFormatting"]
        } else {
            &[PASS]
        };
        assert_eq!(rig.answer(APP, answer), then, "{name}");
    }
}

/// A comparison that failed is no move, as NVDA's bookmark that raised
/// (`editableText.py` 127 to 137); one the provider refused, of two texts,
/// is.
#[test]
fn a_failed_comparison_is_no_move_and_a_refused_one_is() {
    let compared = |outcome| {
        super::inputs::answered(vec![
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
        let then: &[&str] = if ends {
            &["ask 40 ReadTextWithFormatting"]
        } else {
            &[PASS]
        };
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
        if did == ["ask 40 ReadTextWithFormatting"] {
            break;
        }
        did.nothing();
        assert_eq!(rig.pass(Duration::from_millis(10)), [PASS]);
        passes += 1;
    }
    assert_eq!(passes, 14);
    assert_eq!(rig.now.since(began), Ok(100_000));
    assert_eq!(
        rig.answer(APP, super::inputs::answered(vec![spoken("alpha")])),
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

    // The read is given up once the user has been elsewhere for half a second, by
    // when the wait's time is over: the line is read at the caret as it is now.
    let mut rig = waiting();
    let left = rig.last(APP);
    rig.goes_to(&[30]);
    let did = ["ask 40 Caret", "cancel 40 Withdrawn"];
    assert_eq!(rig.pass(CHECK), did);
    let left = format!("left {}", rig.request(left));
    assert_eq!(rig.decided(), [left]);
    let read = super::inputs::answered(vec![caret()]);
    assert_eq!(rig.answer(APP, read), ["ask 40 ReadTextWithFormatting"]);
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
        rig.answer(APP, super::inputs::answered(steps)),
        ["keys held 1"]
    );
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
    let aborted = format!("aborted {}", rig.request(read));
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
    focuses(&mut rig, 2, 1).nothing();
    assert_eq!(rig.answer(APP, unmoved()), ["ask 40 Caret"]);
    assert_eq!(
        rig.answer(APP, super::inputs::answered(vec![caret()])),
        ["ask 40 ReadTextWithFormatting"]
    );
    assert_eq!(
        rig.answer(APP, super::inputs::answered(vec![spoken("beta")])),
        ["say beta", "ask Listener Read Ancestors"]
    );
}

/// A desktop switch drained in a pass ends the wait, and nothing is said of
/// the key: only the switch's own job speaks, next.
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

/// A caret event or a change of the text waiting within 60 ms of the key ends
/// the wait as a move, read after the test (`editableText.py` 104 to 111); one
/// waiting later is left to the reads.
#[test]
fn a_caret_event_or_a_text_change_counts_only_within_60_ms() {
    for kind in [
        EventKind::UiaTextSelectionChanged,
        EventKind::UiaTextChanged,
    ] {
        for (late, then) in [
            (Duration::ZERO, "ask 40 Caret"),
            (Duration::from_millis(61), PASS),
        ] {
            let mut rig = waiting();
            rig.tell(kind, 1).nothing();
            rig.pass(late).nothing();
            let did = rig.answer(APP, unmoved());
            assert_eq!(did, [then], "{kind:?} {late:?}");
        }
    }
}

/// `IA2_EVENT_TEXT_CARET_MOVED` waiting ends the wait too, as NVDA queues it
/// as `caret` (`internalWinEventHandler.py` 59), whatever its object.
#[test]
fn an_ia2_caret_event_ends_the_wait() {
    let mut rig = waiting();
    let moved = super::drain::win(EventKind::Ia2CaretMoved, super::msaa::client(0));
    rig.heard(moved).nothing();
    let did = rig.answer(APP, unmoved());
    assert_eq!(did, [super::drain::reads(&[9])]);
    assert_eq!(super::drain::accepts(&mut rig, &[9]), ["ask 40 Caret"]);
}

/// An edit field read by UI Automation whose nearest window, 9, nobody has
/// asked for its own object yet, in the wait of a caret key; an MSAA caret
/// event has come, and that object is asked.
fn window_asked_at_a_caret_event() -> Rig {
    let mut rig = edit_field();
    rig.change(|core| {
        let role = Some(Role::EditableText);
        let class = ClassRead::of_role(NodeApi::Uia, role);
        let caret = CaretTarget::of_element(&class, Some(&fixtures::window(9)));
        let window = verbatim_model::WindowHandle::of::<1>();
        LastQueuedFocus::set_committed(core, QueuedObject::unnamed(window, role, caret));
    })
    .nothing();
    let mut rig = waiting_in(rig);
    caret_drawn(&mut rig);
    assert_eq!(super::drain::accepts(&mut rig, &[9]), ["ask 40 Read"]);
    rig
}

/// The MSAA caret moves while a pass's read is out, which finds nothing.
fn caret_drawn(rig: &mut Rig) {
    let ids = super::drain::ids(9, verbatim_model::objects::objid::CARET, 0);
    rig.heard(super::drain::win(EventKind::SystemCaret, ids))
        .nothing();
    assert_eq!(rig.answer(APP, unmoved()), [super::drain::reads(&[9])]);
}

/// In a control read by UI Automation that is an `IAccessible2` object too,
/// as a browser's is, the MSAA caret moves before the text a reader is given
/// has the new caret. Its event does not end the wait, or the line the caret
/// had left was said (Edge, 7 of 80 keys); the text's own selection change
/// does, and the line said is the new one. Its window is asked once.
#[test]
fn an_msaa_caret_event_leaves_an_ia2_controls_wait_to_its_own_events() {
    let mut rig = window_asked_at_a_caret_event();
    let own = super::msaa::ia2(
        fixtures::node_read(20, 9, PropertyReads::default()),
        None,
        -5,
    );
    assert_eq!(
        super::msaa::answers(&mut rig, vec![Done::Read(own)]),
        [PASS]
    );
    caret_drawn(&mut rig);
    assert_eq!(super::drain::accepts(&mut rig, &[9]), [PASS]);
    assert_eq!(rig.decided(), ["refused Ia2Focus", "refused Ia2Focus"]);
    rig.tell(EventKind::UiaTextSelectionChanged, 1).nothing();
    assert_eq!(rig.answer(APP, unmoved()), ["ask 40 Caret"]);
    let read = super::inputs::answered(vec![caret()]);
    assert_eq!(rig.answer(APP, read), ["ask 40 ReadTextWithFormatting"]);
    let said = rig.answer(APP, super::inputs::answered(vec![spoken("beta")]));
    assert_eq!(said, ["say beta"]);
}

/// One that is no `IAccessible2` object takes the event, as Visual Studio's
/// text needs it (#13098), which raises no caret event of its own.
#[test]
fn an_msaa_caret_event_ends_the_wait_of_a_control_that_is_no_ia2_object() {
    let mut rig = window_asked_at_a_caret_event();
    let own = fixtures::msaa_read(20, 9, PropertyReads::default());
    let did = super::msaa::answers(&mut rig, vec![Done::Read(own)]);
    assert_eq!(did, ["ask 40 Caret"]);
}

/// Sequence A: a UI Automation focus that is not native, told while the
/// caret is awaited, is dropped as it arrives, so the wait goes on, as NVDA
/// never queues it (`UIAHandler/__init__.py` 887): its window's class
/// decides nothing and its probe found no provider. One with no found
/// window the listener does not tell.
#[test]
fn a_ui_automation_focus_that_is_not_native_leaves_the_wait_running() {
    let mut rig = waiting();
    let probe = super::inputs::probe(9, ProviderAnswer::NoProvider, rig.now.0);
    let tell = ReaderUiaFocusTell {
        window: fixtures::window_of_class(9, "Undecided"),
        checked: super::inputs::checked(Some(probe)),
        ..fixtures::focus(7)
    };
    rig.heard(ListenerTell::UiaFocus(tell)).nothing();
    // It is refused as not native, on the tell's own trace.
    assert_eq!(rig.decided(), ["refused NotNative"]);
    assert_eq!(rig.answer(APP, unmoved()), [PASS]);
}

/// A caret key's wait keeps idle back through its sleeps and its passes, since
/// its job is the queue's front and no outpost holds a wait: the round starts
/// once the job has ended.
#[test]
fn a_caret_wait_keeps_idle_back_through_its_sleeps_and_passes() {
    let mut rig = sleeping();
    let (input, answers) = super::control::await_idle(None, Duration::from_secs(60));
    rig.step(input).nothing();
    assert_eq!(rig.pass(Duration::from_millis(10)), [PASS]);
    assert_eq!(rig.answer(APP, moved()), ["ask 40 ReadTextWithFormatting"]);
    assert_eq!(super::control::answered(&answers), None);
    let said = rig.answer(APP, super::inputs::answered(vec![spoken("beta")]));
    let round = ["say beta", "ask Listener Barrier", "ask 40 Barrier"];
    assert_eq!(said, round);
    assert_eq!(super::control::answered(&answers), None);
}

/// Control pressed during the caret key's wait queues its cut, which is no
/// command, so the pass goes on and the key's line is said after it
/// (NVDA's `isScriptWaiting` counts scripts only).
#[test]
fn control_pressed_during_the_wait_queues_a_cut_and_ends_nothing() {
    let mut rig = waiting();
    let control = Key::at(rig.now)
        .number(2)
        .speech(crate::KeySpeech::Cancels)
        .modifier(true)
        .press();
    let passes = Resolved::Refused(crate::commands::Refused::Passes);
    rig.step(Input::Pressed(control, passes)).nothing();
    assert_eq!(rig.answer(APP, moved()), ["ask 40 ReadTextWithFormatting"]);
    let said = rig.answer(APP, super::inputs::answered(vec![spoken("beta")]));
    assert_eq!(said, ["say beta"]);
}
