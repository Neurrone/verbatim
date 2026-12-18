//! What a focus's text says after its properties, as NVDA's `getObjectSpeech`
//! says it (`speech/speech.py` 905 to 923): read with the focus, only where
//! a focus is committed, and said only of a focus whose text is read.

use verbatim_model::property::TextSummary;
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::fixtures;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use super::APP;
use super::inputs::{NodeRead, answered, focuses, has, identified, texted, walk, with_text};
use super::msaa::{answers, client, committed, drawn, msaa_focus, object_committed};
use super::rig::{Did, Rig};
use crate::Peer;
use crate::sim::{classed, found};

/// A Notepad document, control 1, read by the listener.
fn document() -> NodeRead {
    classed(1, Role::Document, "RichEditD2DPT", Some(true))
}

/// The listener tells of a focus on `read`, control 1, and reads it with no
/// ancestor; the application finds it focused with its text `text`: what
/// Core did then.
#[track_caller]
fn focused(read: NodeRead, text: TextSummary) -> Did {
    focused_in(&mut Rig::listening_with(&[APP]), read, Vec::new(), text)
}

/// As [`focused`], in `rig`, the walk finding `ancestors`.
#[track_caller]
fn focused_in(rig: &mut Rig, read: NodeRead, ancestors: Vec<NodeRead>, text: TextSummary) -> Did {
    assert_eq!(focuses(rig, 1, 1), ["ask Listener Read Ancestors"]);
    let steps = [
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(walk(ancestors, ReaderCrossingWalkEnd::Exhausted)),
    ];
    assert_eq!(rig.answer(Peer::Listener, answered(steps)), ["ask 40 Read"]);
    let asked = rig.read.take().expect("the program's focus was read");
    assert!(asked.contains("TextSummary"), "{asked}");
    let read = with_text(found(1, 1), Some(text));
    rig.answer(APP, answered([StepOutcome::Done(Done::Read(read))]))
}

/// A UI Automation document says the line at its caret after its
/// properties (`speech/speech.py` 914 to 923).
#[test]
fn a_ui_automation_document_says_its_caret_line() {
    let line = TextSummary::Line("alpha beta\r".to_owned());
    assert_eq!(
        focused(document(), line),
        committed("c1 Document alpha beta\r")
    );
}

/// A selection is said as "selected" and its text, a large one as its
/// count of characters, code points as Python's `len` counts them, at 512
/// or more (`speech/speech.py` 1254 to 1330).
#[test]
fn a_selection_says_selected_and_its_text_or_its_count() {
    let selected = |text: String| TextSummary::Selected(text);
    let said = |text: &str| committed(&format!("c1 Document {text}"));
    let short = focused(document(), selected("hello".to_owned()));
    assert_eq!(short, said(r#"Preselected(Text("hello"))"#));
    // 511 characters, each of two UTF-16 units, is not large.
    let below = "\u{1f600}".repeat(511);
    let did = focused(document(), selected(below.clone()));
    assert_eq!(did, said(&format!("Preselected(Text({below:?}))")));
    let large = focused(document(), selected("a".repeat(512)));
    assert_eq!(large, said("Preselected(Characters(512))"));
}

/// A focus whose text is not read, as NVDA's `_hasNavigableText` is false
/// for it, says no text, whatever its read gave.
#[test]
fn a_focus_whose_text_is_not_read_says_none() {
    let button = classed(1, Role::Button, "Button", None);
    let line = TextSummary::Line("alpha".to_owned());
    assert_eq!(focused(button, line), committed("c1 Button"));
}

/// An empty classic edit control says "blank" after its properties, as
/// `getTextInfoSpeech` says a blank line (`speech/speech.py` 1936 to
/// 1940), its text read in the same request as the object and its
/// ancestors.
#[test]
fn an_empty_classic_edit_says_blank() {
    for line in ["", "\r\n", " \u{a0}"] {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(msaa_focus(&mut rig, client(0), "Edit"), ["ask 40 Read"]);
        drawn(&mut rig, 20, client(0));
        let read = super::caret::classic_edit_read;
        let text = TextSummary::Line(line.to_owned());
        let steps = vec![
            Done::Read(texted(read(false), Some(text))),
            walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
        ];
        let said = object_committed("c20 EditableText Blank");
        assert_eq!(answers(&mut rig, steps), said, "{line:?}");
    }
}

/// A classic edit's focus is read with its text in one step, so that its
/// reader reads its `accState`, which its states and its text's read both
/// take, once.
#[test]
fn a_classic_edits_focus_reads_its_text_in_its_own_read() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(msaa_focus(&mut rig, client(0), "Edit"), ["ask 40 Read"]);
    let read = vec![Done::Read(super::msaa::candidate(20, client(0), true))];
    assert_eq!(answers(&mut rig, read), ["ask 40 Read Ancestors"]);
    let asked = rig.read.take().expect("the focus was read");
    assert!(
        asked.contains("States") && asked.contains("TextSummary"),
        "{asked}"
    );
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
        has(PropertyId::WindowClass, text("RichEditD2DPT")),
        has(PropertyId::HasTextPattern, PropertyValue::Flag(true)),
        has(PropertyId::IsContent, PropertyValue::Flag(true)),
    ]);
    let ancestor = identified(2, 1, entered);
    let mut rig = Rig::listening_with(&[APP]);
    let line = TextSummary::Line("alpha".to_owned());
    let did = focused_in(&mut rig, document(), vec![ancestor], line);
    let said = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c2 Document",
        "say c1 Document alpha",
    ];
    assert_eq!(did, said);
}

/// A UI Automation focus whose walk the outpost completes through an MSAA
/// window reads its text in the completion's read of the program's focus.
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
    let mut focus = with_text(found(1, 1), Some(TextSummary::Line("alpha".to_owned())));
    focus.node = fixtures::node(101, 1);
    let ancestors = vec![super::msaa::ancestor(5, 5, false)];
    let steps = vec![
        Done::Read(focus),
        walk(ancestors, ReaderCrossingWalkEnd::Exhausted),
    ];
    assert_eq!(answers(&mut rig, steps), committed("c1 Document alpha"));
}

/// A focus event's fresh read of the focus, as a change of its value makes
/// (`machinery/what/run.rs`), reads no text.
#[test]
fn a_fresh_read_of_the_focus_reads_no_text() {
    use crate::machinery::what::{On, fresh};
    let mut rig = Rig::listening_with(&[APP]);
    let line = TextSummary::Line("alpha".to_owned());
    let did = focused_in(&mut rig, document(), Vec::new(), line);
    assert_eq!(did, committed("c1 Document alpha"));
    let probed = rig.probe(|mut cx| async move {
        let focus = cx.read(|core| core.focus().focus_handle());
        let focus = focus.expect("a focus is committed");
        fresh(&mut cx, &On::Focus(focus)).await?;
        Ok(())
    });
    assert_eq!(probed, ["ask 40 Read"]);
    let asked = rig.read.take().expect("the focus was read");
    assert!(!asked.contains("TextSummary"), "{asked}");
}

/// A focus whose node has no text a step reads, an `IAccessible2` object
/// until the `IAccessible2` text item, asks no text: its read is the object
/// and its ancestors alone.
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
    let said = object_committed("c20 EditableText");
    assert_eq!(answers(&mut rig, steps), said);
}

/// A UI Automation focus whose program reports another element focused has
/// no node, and says no text, where NVDA says the selection or caret line
/// of the object it announces (`docs/parity/focus-announcement.md`, "Text
/// on focus").
#[test]
fn a_focus_whose_program_reports_another_element_says_no_text() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let steps = [
        StepOutcome::Done(Done::Read(document())),
        StepOutcome::Done(walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted)),
    ];
    assert_eq!(rig.answer(Peer::Listener, answered(steps)), ["ask 40 Read"]);
    let other = with_text(found(2, 1), Some(TextSummary::Line("alpha".to_owned())));
    let did = rig.answer(APP, answered([StepOutcome::Done(Done::Read(other))]));
    let said = [
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c1 Document",
    ];
    assert_eq!(did, said);
}
