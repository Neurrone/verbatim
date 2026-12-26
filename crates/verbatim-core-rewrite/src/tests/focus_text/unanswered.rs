//! A focus whose program stops answering before its element is found, at the
//! first request made of it or as the element of the focus's own window is read:
//! said at once without its text, and read by its caret keys once the program
//! answers.

use std::time::Duration;

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{FocusTextKind, GestureId, KeySeq, Role, State, WindowHandle};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{Outcome, ReaderChecked, UiaEvent, fixtures};

use super::{WITH_NO_TEXT, document, moved_on};
use crate::commands::Resolved;
use crate::features::StatesRead;
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::machinery::reducer::CHECK;
use crate::sim::found;
use crate::tests::APP;
use crate::tests::caret::{PASS, moved};
use crate::tests::events::states_now;
use crate::tests::inputs::{
    answered, answers as read_of, control, control_of, finds, focus_tell, focuses, has, identified,
    says, walk,
};
use crate::tests::rig::{Did, Rig};
use crate::tests::settings::{caret, line, spoken};
use crate::{Goes, Input, Peer};

/// The document read by the listener as the first focus since Verbatim started,
/// its walk ending with `end`, which has `asked` for its element.
#[track_caller]
fn told(end: ReaderCrossingWalkEnd, asked: &str) -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let steps = [
        StepOutcome::Done(Done::Read(document())),
        StepOutcome::Done(walk(Vec::new(), end)),
    ];
    assert_eq!(rig.answer(Peer::Listener, answered(steps)), [asked]);
    rig
}

/// The document committed as its program stopped answering, at each request its
/// focus makes of it: the program's focused element; the same with the rest of
/// a walk that ended at an MSAA window; its window's element.
fn stopped() -> [Rig; 3] {
    let msaa = ReaderCrossingWalkEnd::Msaa(WindowHandle::of::<5>());
    [
        told(ReaderCrossingWalkEnd::Exhausted, "ask 40 Read"),
        told(msaa, "ask 40 Read Ancestors"),
        moved_on(),
    ]
    .map(|mut rig| {
        assert_eq!(rig.answer(APP, Outcome::NotResponding), WITH_NO_TEXT);
        rig.goes_to(&[1]);
        rig.decided();
        rig
    })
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
    for mut rig in stopped() {
        assert_eq!(text_kind(&mut rig), FocusTextKind::Field);
        let still = ReaderChecked {
            kept: [(fixtures::sent(1, 1), Ok(true))].into_iter().collect(),
            ..fixtures::checked()
        };
        // Told again, it is no new focus, and its control is looked for.
        assert_eq!(rig.heard(focus_tell(1, 1, Some(still))), ["ask 40 Read"]);
        assert_eq!(rig.decided(), ["refused Repeat"]);
        rig.answer(APP, Outcome::NotResponding).nothing();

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
}

/// Shift+Right is pressed, key `key`, which the hook passes on.
#[track_caller]
fn selects(rig: &mut Rig, key: u64) -> Did {
    let gesture = GestureId::parse("kb:shift+rightarrow").expect("a gesture");
    let resolved = crate::commands::resolve(&rig.reducer.core(), &gesture);
    let speech = crate::KeySpeech::Untouched;
    let press = crate::Press::new(KeySeq::new(key), Goes::NOW, rig.now, speech, false);
    rig.step(Input::Pressed(press, resolved))
}

/// A key that selects finds the control too, once its program answers, and its
/// selection is held, so that the next change is said. The key after it, pressed
/// while the search was out, takes no second search, and one pressed later is no
/// command.
#[test]
fn a_selecting_key_ends_the_search_too() {
    for mut rig in stopped() {
        assert_eq!(selects(&mut rig, 1), ["ask 40 Read"]);
        rig.answer(APP, Outcome::NotResponding).nothing();

        assert_eq!(selects(&mut rig, 2), ["ask 40 Read"]);
        selects(&mut rig, 3).nothing();
        assert_eq!(finds(&mut rig, 1, 1), ["ask 40 Follow", "ask 40 Caret"]);
        let watch = rig.asked[rig.asked.len() - 2].1;
        rig.answer(APP, answered(vec![caret()])).nothing();
        selects(&mut rig, 4).nothing();
        let tell = fixtures::followed(UiaEvent::TextSelectionChanged, 1);
        let read = rig.followed_pumped(APP, watch, tell);
        assert_eq!(read, ["ask 40 Caret CompareSelection"]);
        rig.answer(APP, Outcome::NotThere).nothing();
    }
}

/// The caret key held as `sent` moves the caret to the line "beta".
#[track_caller]
fn says_beta(rig: &mut Rig, sent: &str) {
    let steps = vec![caret(), line("alpha")];
    assert_eq!(rig.answer(APP, answered(steps)), [sent, PASS]);
    assert_eq!(rig.answer(APP, moved()), ["ask 40 ReadTextWithFormatting"]);
    let did = rig.answer(APP, answered(vec![spoken("beta")]));
    assert_eq!(did, ["say beta"]);
}

/// The next focus told is another control's, so a key pressed before it runs on
/// a focus that is gone: it goes unsaid and asks nothing.
#[test]
fn a_key_of_a_focus_left_since_asks_for_no_node() {
    for mut rig in stopped() {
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
}

/// A program that answers, to both requests of the search, that another element
/// is the focus, or that nothing is there, as once its window is destroyed, has
/// none for it: the key goes, and the hook holds no more of them.
#[test]
fn a_program_with_no_such_element_ends_the_search() {
    let other: fn(&mut Rig) -> Did = |rig| finds(rig, 3, 1);
    let gone: fn(&mut Rig) -> Did = |rig| rig.answer(APP, Outcome::NotThere);
    for answers in [other, gone] {
        for mut rig in stopped() {
            assert_eq!(down(&mut rig, 1), ["ask 40 Read"]);
            assert_eq!(answers(&mut rig), ["ask 40 Read"]);
            assert_eq!(answers(&mut rig), ["keys held 1"]);
            assert_eq!(text_kind(&mut rig), FocusTextKind::None);
        }
    }
}

/// A document whose program answered that it has no such element, and one whose
/// outpost ended, have no node: a caret key is held no more, and goes as soon as
/// one held before reaches Core, and Shift and an arrow is no command. Neither
/// asks anything nor says anything.
#[test]
fn a_key_on_a_focus_with_no_node_goes_and_asks_nothing() {
    let unfound = || {
        let mut rig = moved_on();
        assert_eq!(rig.answer(APP, Outcome::NotThere), WITH_NO_TEXT);
        rig
    };
    let detached = || {
        let mut rig = told(ReaderCrossingWalkEnd::Exhausted, "ask 40 Read");
        let ended = rig.step(Input::PipeEnded(rig.generation(APP)));
        assert_eq!(ended, [&["close gone"], &WITH_NO_TEXT[..]].concat());
        assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
        assert!(rig.read(|core| core.focus().detached()));
        let ends = ["ended 40 6", "exited 6 Deliberate(PipeClosed)"];
        assert_eq!(rig.decided(), ends);
        assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
        rig
    };
    for (no_node, mut rig) in [("unfound", unfound()), ("detached", detached())] {
        rig.goes_to(&[1]);
        assert!(rig.read(|core| core.focus().node()).is_none(), "{no_node}");
        assert_eq!(text_kind(&mut rig), FocusTextKind::None, "{no_node}");
        let held = crate::tests::keys::held(1, rig.now);
        let gesture = GestureId::parse("kb:downarrow").expect("a gesture");
        let resolved = crate::commands::resolve(&rig.reducer.core(), &gesture);
        let did = rig.step(Input::Pressed(held, resolved));
        assert_eq!(did, ["keys held 1"], "{no_node}");
        selects(&mut rig, 2).nothing();
        assert!(rig.idle(), "{no_node}");
    }
}

/// Space is pressed, key `key`, which is no command.
#[track_caller]
fn space(rig: &mut Rig, key: u64) -> Did {
    let gesture = GestureId::parse("kb:space").expect("a gesture");
    let resolved = crate::commands::resolve(&rig.reducer.core(), &gesture);
    let speech = crate::KeySpeech::Untouched;
    let press = crate::Press::new(KeySeq::new(key), Goes::NOW, rig.now, speech, false);
    rig.step(Input::Pressed(press, resolved))
}

/// The states `states`, as a read gives them.
fn states(states: &[State]) -> PropertyValue {
    PropertyValue::States(states.iter().copied().collect())
}

/// A check box said as its program stopped answering, its element not found.
#[track_caller]
fn check_box() -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let given = [
        has(PropertyId::Role, PropertyValue::Role(Role::CheckBox)),
        has(PropertyId::States, states(&[State::Checkable])),
    ];
    let steps = [
        StepOutcome::Done(Done::Read(identified(1, 1, control_of(1, given)))),
        StepOutcome::Done(walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted)),
    ];
    assert_eq!(rig.answer(Peer::Listener, answered(steps)), ["ask 40 Read"]);
    let said = rig.answer(APP, Outcome::NotResponding);
    assert_eq!(said.said(), ["say c1 CheckBox not Checked"]);
    rig
}

/// The check box's states are read, ticked.
#[track_caller]
fn ticked(rig: &mut Rig) -> Did {
    let given = read_of::<StatesRead>([
        has(PropertyId::Role, PropertyValue::Role(Role::CheckBox)),
        has(
            PropertyId::States,
            states(&[State::Checkable, State::Checked]),
        ),
    ]);
    let read = identified(1, 1, given);
    rig.answer(APP, answered([StepOutcome::Done(Done::Read(read))]))
}

/// A program stops answering as its check box gets the focus. The first Space
/// after it answers finds the check box, watches it, and says what changed since
/// it was said, whichever of the change and the search came first, and once; the
/// key while it is still silent says nothing, and the key after asks for no node.
#[test]
fn any_key_finds_a_check_box_whose_program_hung() {
    let mut rig = check_box();
    assert_eq!(space(&mut rig, 1), ["ask 40 Read"]);
    rig.answer(APP, Outcome::NotResponding).nothing();

    assert_eq!(space(&mut rig, 2), ["ask 40 Read"]);
    assert_eq!(finds(&mut rig, 1, 1), ["ask 40 Follow"]);
    let watch = rig.last(APP);
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["ask 40 Read"]);
    assert_eq!(ticked(&mut rig), ["say Checked", "ask 40 Read"]);
    // The name, value and description, which did not change.
    for asks in [["ask 40 Read"].as_slice(), &["ask 40 Read"], &[]] {
        assert_eq!(rig.answer(APP, Outcome::NotThere), *asks);
    }
    // The program tells of the same tick, then of its end.
    let both = [State::Focused, State::Checkable, State::Checked];
    states_now(&mut rig, watch, &both).nothing();
    let unticked = states_now(&mut rig, watch, &both[..2]);
    assert_eq!(rig.decided(), Vec::<String>::new());
    assert_eq!(unticked, ["say not Checked"]);
    space(&mut rig, 3).nothing();
}

/// Ten keys typed at a silent program, and its focus told again, ask for the
/// check box once. A command runs at once beside that search, and so does the
/// focus of another control, whose commit ends it: they once waited for ten
/// searches, one after another.
#[test]
fn keys_at_a_silent_program_make_one_search_that_nothing_waits_for() {
    let mut rig = check_box();
    assert_eq!(space(&mut rig, 1), ["ask 40 Read"]);
    for key in 2..=10 {
        space(&mut rig, key).nothing();
    }
    let still = ReaderChecked {
        kept: [(fixtures::sent(1, 1), Ok(true))].into_iter().collect(),
        ..fixtures::checked()
    };
    rig.heard(focus_tell(1, 1, Some(still))).nothing();
    assert_eq!(rig.decided(), ["refused Repeat"]);

    let speech = crate::KeySpeech::Untouched;
    let press = crate::Press::new(KeySeq::new(11), Goes::NOW, rig.now, speech, false);
    let title = Resolved::Runs(says("title").into());
    assert_eq!(rig.step(Input::Pressed(press, title)), ["say title"]);

    assert_eq!(focuses(&mut rig, 2, 2), ["ask Listener Read Ancestors"]);
    let steps = [
        StepOutcome::Done(Done::Read(control(2, 2))),
        StepOutcome::Done(walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted)),
    ];
    let search = rig.last(APP);
    assert_eq!(rig.answer(Peer::Listener, answered(steps)), ["ask 40 Read"]);
    let read = rig.last(APP);
    assert_ne!(read, search);
    let found = answered([StepOutcome::Done(Done::Read(found(2, 2)))]);
    let did = rig.answers(APP, read, found);
    let said = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c2",
    ];
    assert_eq!(did, said);
}

/// Three keys are pressed before the one search answers: it finds the check box,
/// and what they did is said, once.
#[test]
fn a_search_that_answers_late_says_what_the_keys_did() {
    let mut rig = check_box();
    assert_eq!(space(&mut rig, 1), ["ask 40 Read"]);
    space(&mut rig, 2).nothing();
    space(&mut rig, 3).nothing();
    rig.pass(CHECK).nothing();
    assert_eq!(finds(&mut rig, 1, 1), ["ask 40 Follow"]);
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["ask 40 Read"]);
    assert_eq!(ticked(&mut rig), ["say Checked", "ask 40 Read"]);
}

/// A caret key searches itself, in place of the search out for the key before
/// it, so that one search is out at a time.
#[test]
fn a_caret_key_takes_over_the_search_of_the_key_before_it() {
    for mut rig in stopped() {
        assert_eq!(space(&mut rig, 1), ["ask 40 Read"]);
        let did = down(&mut rig, 2);
        assert_eq!(did, ["ask 40 Read", "cancel 40 Withdrawn"]);
        let asked = ["ask 40 Follow", "ask 40 Caret ReadText"];
        assert_eq!(finds(&mut rig, 1, 1), asked);
        says_beta(&mut rig, "keys held 2");
    }
}

/// The listener could not read a focus, so nothing was said of it. Told again
/// once its program answers, it is read as a new one.
#[test]
fn a_focus_that_gave_up_is_no_repeat() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    rig.answer(Peer::Listener, Outcome::NotResponding).nothing();
    let still = ReaderChecked {
        kept: [(fixtures::sent(1, 1), Ok(true))].into_iter().collect(),
        ..fixtures::checked()
    };
    let again = rig.heard(focus_tell(1, 1, Some(still)));
    assert_eq!(again, ["ask Listener Read Ancestors"]);
    let gave_up = "gave up focus after waiting: GaveUp(Unanswered(NotResponding))";
    assert_eq!(rig.decided(), [gave_up]);
}

/// The user goes to another window while the program does not answer: nothing is
/// said of the focus left, and none is committed.
#[test]
fn a_focus_left_while_its_program_hangs_is_not_said() {
    let mut rig = told(ReaderCrossingWalkEnd::Exhausted, "ask 40 Read");
    rig.goes_to(&[3]);
    assert_eq!(rig.pass(CHECK), ["cancel 40 Withdrawn"]);
    let gave_up = "gave up focus after waiting: GaveUp(Unanswered(Left))";
    assert_eq!(rig.decided(), ["left 9", gave_up]);
    assert_eq!(text_kind(&mut rig), FocusTextKind::None);
    assert!(rig.read(|core| core.focus().focus_handle().is_none()));
}

/// The listener's own read of the focus hung, so that nothing whole is known of
/// it: nothing is said, and no focus is committed.
#[test]
fn a_focus_the_listener_could_not_read_is_not_said() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    rig.answer(Peer::Listener, Outcome::NotResponding).nothing();
    let gave_up = "gave up focus after waiting: GaveUp(Unanswered(NotResponding))";
    assert_eq!(rig.decided(), [gave_up]);
    assert!(rig.read(|core| core.focus().focus_handle().is_none()));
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

/// Nor does its caret key ask for that element, once its program answers.
#[test]
fn a_key_inside_a_larger_window_asks_for_no_window_element() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let steps = [
        StepOutcome::Done(Done::Read(document())),
        StepOutcome::Done(walk(vec![control(5, 1)], ReaderCrossingWalkEnd::Exhausted)),
    ];
    assert_eq!(rig.answer(Peer::Listener, answered(steps)), ["ask 40 Read"]);
    assert_eq!(rig.answer(APP, Outcome::NotResponding), WITH_NO_TEXT);
    assert_eq!(down(&mut rig, 1), ["ask 40 Read"]);
    assert_eq!(finds(&mut rig, 3, 1), ["keys held 1"]);
    assert_eq!(text_kind(&mut rig), FocusTextKind::None);
}
