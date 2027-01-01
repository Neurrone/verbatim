//! What a focus's text says after its properties, as NVDA's `getObjectSpeech`
//! says it (`speech/speech.py` 905 to 923): read by the text steps on the
//! committed focus's node, in one request after its commit, only for a
//! focus whose text is read.

use verbatim_model::{FocusTextKind, Role, WindowHandle};
use verbatim_protocol::peer::batch::{Done, Missing, RangeText, StepOutcome};
use verbatim_protocol::peer::batch::{ReaderCaretAt, ReaderHeldSelection};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{NodeRef, Outcome, fixtures, step};

mod unanswered;

use super::APP;
use super::effects::at;
use super::inputs::{
    NodeRead, answered, checked_with, finds, focus_tell, focuses, has, identified, walk,
};
use super::msaa::{answers, client, drawn, msaa_focus};
use super::pump::found_104;
use super::rig::{Did, Rig};
use super::settings::{caret, line, spoken};
use crate::probe::{self, EntryScript, Nothing};
use crate::sim::{classed, found, in_window_of};
use crate::{Cx, Decision, Ended, GaveUp, Peer, Verdict};

use super::inputs::{CLASSIC_TEXT, FOCUS_TEXT as TEXT};

/// A Notepad document, control 1, read by the listener.
fn document() -> NodeRead {
    classed(1, Role::Document, "RichEditD2DPT", Some(true))
}

/// The commit of a UI Automation focus whose watch was sent, up to its
/// handler's read of its text.
fn reading() -> [&'static str; 4] {
    [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        TEXT,
    ]
}

/// The listener tells of a focus on `read`, control 1, and reads it with
/// the walk finding `ancestors`; the application finds it focused: what
/// Core did then.
#[track_caller]
fn committing(rig: &mut Rig, read: NodeRead, ancestors: Vec<NodeRead>) -> Did {
    assert_eq!(focuses(rig, 1, 1), ["ask Listener Read Ancestors"]);
    let steps = [
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(walk(ancestors, ReaderCrossingWalkEnd::Exhausted)),
    ];
    assert_eq!(rig.answer(Peer::Listener, answered(steps)), ["ask 40 Read"]);
    let asked = rig.read.take().expect("the program's focus was read");
    assert!(asked.contains("common: []"), "{asked}");
    rig.answer(APP, answered([StepOutcome::Done(Done::Read(found(1, 1)))]))
}

/// The text's answer: the caret, with a selection when `selected`, the
/// selection's text `range`, and the caret's line `line_text`.
fn text(selected: bool, range: RangeText, line_text: &str) -> Vec<StepOutcome> {
    let caret = if selected {
        StepOutcome::Done(Done::Caret(ReaderCaretAt {
            caret: fixtures::sent(1, 1),
            selection: Some(ReaderHeldSelection {
                start: fixtures::sent(4, 1),
                end: fixtures::sent(5, 1),
                at_text_start: false,
            }),
            held: fixtures::sent(2, 1),
            offsets: None,
            char_offset: None,
        }))
    } else {
        caret()
    };
    vec![
        caret,
        StepOutcome::Done(Done::ReadRange(range)),
        spoken(line_text),
    ]
}

/// A range's text, whole.
fn whole(text: &str) -> RangeText {
    RangeText {
        text: text.to_owned(),
        truncated: false,
        characters: u32::try_from(text.chars().count()).expect("a short text"),
        padded: None,
    }
}

/// A focused document whose text answers `answer`: what was said.
#[track_caller]
fn said(answer: Vec<StepOutcome>) -> Did {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(committing(&mut rig, document(), Vec::new()), reading());
    rig.answer(APP, answered(answer))
}

/// A selection is said as "selected" and its text, a large one as its
/// count of characters, code points as Python's `len` counts them, at 512
/// or more (`speech/speech.py` 1254 to 1330).
#[test]
fn a_selection_says_selected_and_its_text_or_its_count() {
    let selected = |text: &str| said(self::text(true, whole(text), "alpha"));
    let says = |text: &str| [format!("say c1 Document {text}")];
    assert_eq!(selected("hello"), says(r#"Preselected(Text("hello"))"#));
    // 511 characters, each of two UTF-16 units, is not large.
    let below = "\u{1f600}".repeat(511);
    let did = selected(&below);
    assert_eq!(did, says(&format!("Preselected(Text({below:?}))")));
    let large = selected(&"a".repeat(512));
    assert_eq!(large, says("Preselected(Characters(512))"));
}

/// A selection longer than a range step answers says the count of its
/// whole text, which the step answers beside the part read, as NVDA, which
/// reads it whole, says it (`speech/speech.py` 1328 to 1334).
#[test]
fn a_selection_cut_says_the_count_of_its_whole_text() {
    let cut = RangeText {
        text: "a".repeat(600),
        truncated: true,
        characters: 2_000_000,
        padded: None,
    };
    let did = said(text(true, cut, "alpha"));
    assert_eq!(did, ["say c1 Document Preselected(Characters(2000000))"]);
}

/// A text with no caret, whose selection array is empty, says its first
/// line, read after (`speech/speech.py` 905 to 916), its ending as it is.
#[test]
fn a_text_with_no_caret_says_its_first_line() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(committing(&mut rig, document(), Vec::new()), reading());
    let none = || StepOutcome::NotThere(Missing::Object);
    let answer = vec![none(), none(), none()];
    assert_eq!(
        rig.answer(APP, answered(answer)),
        ["ask 40 ReadTextWithFormatting"]
    );
    assert_eq!(rig.text_at.take().as_deref(), Some("Start"));
    let did = rig.answer(APP, answered([spoken("first\r")]));
    assert_eq!(did, ["say c1 Document first\r"]);
}

/// An empty classic edit control says "blank" after its properties, as
/// `getTextInfoSpeech` says a blank line (`speech/speech.py` 1936 to
/// 1940), its text read in one request after its commit.
#[test]
fn an_empty_classic_edit_says_blank() {
    for empty in ["", "\r\n", " \u{a0}"] {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(msaa_focus(&mut rig, client(0), "Edit"), ["ask 40 Read"]);
        drawn(&mut rig, 20, client(0));
        let read = super::caret::classic_edit_read;
        let steps = vec![
            Done::Read(read(false)),
            walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
        ];
        let committed = [
            "work FocusWindow(Foreground)",
            "stop all speech",
            CLASSIC_TEXT,
        ];
        assert_eq!(answers(&mut rig, steps), committed, "{empty:?}");
        let mut read = text(false, whole(""), empty);
        read.truncate(2);
        read.push(line(empty));
        let did = rig.answer(APP, answered(read));
        assert_eq!(did, ["say c20 EditableText Blank"], "{empty:?}");
    }
}

/// An ancestor the focus enters says no text (`speech/speech.py` 878 to
/// 879): only the focus's is read, so an entered document, whose text a
/// focus on it would say, says its properties alone.
#[test]
fn an_entered_ancestor_says_no_text() {
    use verbatim_model::property::{PropertyId, PropertyValue};
    let text = |text: &str| PropertyValue::Text(text.to_owned());
    let entered = super::inputs::answers::<crate::features::EnteredRead>([
        has(PropertyId::Name, text("c2")),
        has(PropertyId::Role, PropertyValue::Role(Role::Document)),
        in_window_of("RichEditD2DPT"),
        has(PropertyId::HasTextPattern, PropertyValue::Flag(true)),
        has(PropertyId::IsContent, PropertyValue::Flag(true)),
    ]);
    let ancestor = identified(2, 1, entered);
    let mut rig = Rig::listening_with(&[APP]);
    let did = committing(&mut rig, document(), vec![ancestor]);
    let said = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c2 Document",
        TEXT,
    ];
    assert_eq!(did, said);
    let did = rig.answer(APP, answered(self::text(false, whole(""), "alpha")));
    assert_eq!(did, ["say c1 Document alpha"]);
}

/// A UI Automation focus whose walk the outpost completes through an MSAA
/// window reads its text after its commit, as any other.
#[test]
fn a_completed_focus_says_its_line() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let msaa = ReaderCrossingWalkEnd::Msaa(WindowHandle::of::<5>());
    let steps = [
        StepOutcome::Done(Done::Read(document())),
        StepOutcome::Done(walk(Vec::new(), msaa)),
    ];
    let completion = "ask 40 Read Ancestors";
    assert_eq!(rig.answer(Peer::Listener, answered(steps)), [completion]);
    let mut focus = found(1, 1);
    focus.node = fixtures::node(101, 1);
    let ancestors = vec![super::msaa::ancestor(5, 5, false)];
    let steps = vec![
        Done::Read(focus),
        walk(ancestors, ReaderCrossingWalkEnd::Exhausted),
    ];
    assert_eq!(answers(&mut rig, steps), reading());
    let did = rig.answer(APP, answered(text(false, whole(""), "alpha")));
    assert_eq!(did, ["say c1 Document alpha"]);
}

/// A focus event's fresh read of the focus, as a change of its value makes
/// (`machinery/object.rs`), reads no text.
#[test]
fn a_fresh_read_of_the_focus_reads_no_text() {
    use crate::machinery::commands_and_events::event_data::On;
    use crate::machinery::object::presented;
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(said_in(&mut rig, "alpha"), ["say c1 Document alpha"]);
    let probed = rig.probe(|mut cx| async move {
        let focus = cx.read(|core| core.focus().focus_handle());
        let focus = focus.expect("a focus is committed");
        presented(&mut cx, &On::Focus(focus)).await?;
        cx.say("presented");
        Ok(())
    });
    assert_eq!(probed, ["ask 40 Read"]);
    let read = answered([StepOutcome::Done(Done::Read(document()))]);
    assert_eq!(rig.answer(APP, read), ["say presented"]);
}

/// A read of the focus that another focus replaced gives up: with the
/// entry gone, whose behaviours stand while it is held, the control is not judged afresh
/// as one outside the focus ancestry.
#[test]
fn a_read_of_a_focus_replaced_meanwhile_gives_up() {
    use crate::machinery::commands_and_events::event_data::On;
    use crate::machinery::object::presented;
    use verbatim_protocol::peer::{NodeApi, Unanswered};
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(said_in(&mut rig, "alpha"), ["say c1 Document alpha"]);
    let probed = rig.probe(|mut cx| async move {
        let focus = cx.read(|core| core.focus().focus_handle());
        let focus = focus.expect("a focus is committed");
        cx.change(|core| {
            let window = fixtures::window(1);
            core.commit_ancestry_fixture((NodeApi::Uia, window), Vec::new());
        });
        let read = presented(&mut cx, &On::Focus(focus)).await;
        let gave_up = read.is_err_and(|why| why == Unanswered::NotThere.into());
        cx.say(if gave_up { "gave up" } else { "presented" });
        Ok(())
    });
    assert_eq!(probed, ["ask 40 Read", "cancel 40 Withdrawn"]);
    let read = answered(vec![StepOutcome::Done(Done::Read(document()))]);
    assert_eq!(rig.answer(APP, read), ["say gave up"]);
}

/// A focused document in `rig` whose caret's line is `line_text`: what was
/// said once its text answered.
#[track_caller]
fn said_in(rig: &mut Rig, line_text: &str) -> Did {
    assert_eq!(committing(rig, document(), Vec::new()), reading());
    rig.answer(APP, answered(text(false, whole(""), line_text)))
}

/// A focus whose node has no text a step reads, an `IAccessible2` object
/// until the `IAccessible2` text item, asks no text.
#[test]
fn a_focus_with_no_text_node_asks_no_text() {
    use verbatim_protocol::peer::{ReaderMsaaNodeRef, ReaderNodeRef};
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(msaa_focus(&mut rig, client(0), "Edit"), ["ask 40 Read"]);
    let mut candidate = super::msaa::candidate(20, client(0), true);
    let sent = fixtures::sent(20, super::msaa::WINDOW);
    candidate.node = ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(sent));
    let read = vec![Done::Read(candidate)];
    assert_eq!(answers(&mut rig, read), ["ask 40 Read Ancestors"]);
    let steps = vec![
        Done::Read(super::caret::classic_edit_read(true)),
        walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
    ];
    let said = super::msaa::object_committed("c20 EditableText");
    assert_eq!(answers(&mut rig, steps), said);
}

/// The listener tells of a focus on control 1, the document, and reads it; its
/// program reports control 2 focused, so that the element of the document's
/// own window is asked for.
fn moved_on() -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let steps = [
        StepOutcome::Done(Done::Read(document())),
        StepOutcome::Done(walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted)),
    ];
    assert_eq!(rig.answer(Peer::Listener, answered(steps)), ["ask 40 Read"]);
    assert_eq!(finds(&mut rig, 2, 1), ["ask 40 Read"]);
    let asked = rig.read.take().expect("the window's element was read");
    assert!(asked.contains("Window"), "{asked}");
    rig
}

/// The commit of the document with no node, up to its speech, which has no
/// text.
const WITH_NO_TEXT: [&str; 3] = [
    "work FocusWindow(Foreground)",
    "stop all speech",
    "say c1 Document",
];

/// Notepad's document, focused while the application moves its focus to the
/// window above and back as it comes to the front, so that its program reports
/// that window focused when Core asks: the element of the document's own window
/// is the event's, so the line is said, the document is watched and its caret
/// keys are held, and its focus told again is a repeat.
#[test]
fn a_focus_with_its_own_window_says_its_line_when_the_programs_focus_moved_on() {
    let mut rig = moved_on();
    assert_eq!(finds(&mut rig, 1, 1), reading());
    let did = rig.answer(APP, answered(text(false, whole(""), "alpha")));
    assert_eq!(did, ["say c1 Document alpha"]);
    let node = rig.read(|core| core.focus().node().is_some());
    assert!(node, "the focus has its node");
    let kind = rig.read(|core| crate::features::focus_text(core));
    assert_eq!(kind, FocusTextKind::Field);
    rig.decided();
    let still = checked_with(vec![(1, Ok(true))], None);
    rig.heard(focus_tell(1, 1, Some(still))).nothing();
    assert_eq!(rig.decided(), ["refused Repeat"]);
}

/// A window gone before its element is asked for leaves its focus said with no
/// text, whether the request or its step found it gone.
#[test]
fn a_focus_whose_window_goes_before_its_element_is_read_says_no_text() {
    let step = StepOutcome::NotThere(Missing::Object);
    for gone in [Outcome::NotThere, answered([step])] {
        let mut rig = moved_on();
        assert_eq!(rig.answer(APP, gone), WITH_NO_TEXT);
    }
}

/// The program's reader ends while the window's element is asked for: the focus
/// is committed detached, and the new reader's find attaches it.
#[test]
fn a_reader_that_ends_as_the_windows_element_is_read_detaches_the_focus() {
    let mut rig = moved_on();
    assert_eq!(rig.outpost_ends(APP), WITH_NO_TEXT);
    assert!(rig.read(|core| core.focus().detached()));
}

/// Focus moves to another control while the window's element is asked for: the
/// newer focus waits its turn, as NVDA's next event does, and the first is said
/// with its text until then.
#[test]
fn a_focus_told_as_the_windows_element_is_read_follows_the_first() {
    let mut rig = moved_on();
    focuses(&mut rig, 2, 1).nothing();
    assert_eq!(finds(&mut rig, 1, 1), reading());
    let did = rig.answer(APP, answered(text(false, whole(""), "alpha")));
    let next = ["say c1 Document alpha", "ask Listener Read Ancestors"];
    assert_eq!(did, next);
}

/// A text read with no answer says nothing of the focus, as a focus read
/// with none does: its handler gives up, logged as its entry's outcome.
#[test]
fn a_text_read_with_no_answer_says_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(committing(&mut rig, document(), Vec::new()), reading());
    rig.decided();
    let did = rig.answer(APP, Outcome::NotThere);
    assert_eq!(did, [""; 0]);
    // The handler's giving up is logged as its entry's outcome.
    let ran = std::mem::take(&mut rig.ran);
    let Some(Decision::Entry { entry, outcome, .. }) = ran.last() else {
        panic!("{ran:?}");
    };
    assert_eq!(
        format!("{entry} {outcome:?}"),
        "default::gain_focus GaveUp(GaveUp(Unanswered(NotThere)))"
    );
}

/// Committed and not said is an ending of its own, which a focus that was said does not
/// come to, whatever failed after it.
#[test]
fn a_focus_whose_text_has_no_answer_ends_as_unsaid() {
    async fn settles(mut cx: Cx) -> Result<(), GaveUp> {
        let read = step::Read::<Nothing>::of(focus_subject::<NodeRef>());
        let found = cx.ask(&at(APP, 1), read.with_node()).await?;
        let settled = cx.focus_settles(found.node).await?;
        cx.say(settled.as_str());
        Ok(())
    }
    let document = || NodeRead {
        node: fixtures::node(104, 1),
        ..document()
    };
    let after: EntryScript =
        |_, _, _| Box::pin(async { Err::<Verdict, Ended>(GaveUp::TOO_DEEP.into()) });
    for (answer, ends) in [
        (Outcome::NotResponding, vec!["say Unsaid"]),
        (
            answered(text(false, whole(""), "alpha")),
            vec!["say c1 Document alpha", "say Committed"],
        ),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(rig.probe(settles), ["ask 40 Read"]);
        assert_eq!(found_104(&mut rig), ["ask 40 Read Ancestors"]);
        probe::script([after]);
        let none = walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
        assert_eq!(
            answers(&mut rig, vec![Done::Read(document()), none]),
            reading()
        );
        assert_eq!(rig.answer(APP, answer), ends);
    }
}

/// A focus told while the text is read waits for the handler, as NVDA's
/// next event waits for `speakObject` to return: the old focus is said with
/// its text, and the new focus's commit stops that speech before its own,
/// so no text of the old one is said past the move.
#[test]
fn a_focus_told_during_the_text_read_stops_the_old_ones_speech() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(committing(&mut rig, document(), Vec::new()), reading());
    focuses(&mut rig, 2, 1).nothing();
    let did = rig.answer(APP, answered(text(false, whole(""), "alpha")));
    assert_eq!(
        did,
        ["say c1 Document alpha", "ask Listener Read Ancestors"]
    );
    let steps = [
        StepOutcome::Done(Done::Read(classed(2, Role::Button, "Button", None))),
        StepOutcome::Done(walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted)),
    ];
    assert_eq!(rig.answer(Peer::Listener, answered(steps)), ["ask 40 Read"]);
    let did = rig.answer(APP, answered([StepOutcome::Done(Done::Read(found(2, 1)))]));
    let said = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c2 Button",
    ];
    assert_eq!(did, said);
}
