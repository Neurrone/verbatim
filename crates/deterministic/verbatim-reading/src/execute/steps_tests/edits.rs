//! What the text steps answer of a classic edit control, read by window
//! messages ([`crate::edit`]): which object the edit source answers, and
//! its steps over the offsets it holds.

use super::super::calls_tests::{
    DESKTOP, NOTEPAD, NOTEPAD_TOP, Reader, facts, notepad, place, read,
};
use super::caret;
use crate::platform::{Ancestor, Field, Value};
use crate::platform::{CallError, GoneBy};
use crate::scripted::{Edit, Script, el};
use crate::worker::Progress;
use verbatim_model::State;
use verbatim_model::TextMovement;
use verbatim_model::objects::{HeldIds, MsaaIds, objid};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{TextUnit, WindowHandle};
use verbatim_protocol::peer::PropertyRead;
use verbatim_protocol::peer::batch::{
    BatchStep, Before, Caret, ComparePoints, CompareSelection, Done, Earlier, Move, Op, Point,
    PointOf, ReadRange, ReadText, Redirect, SelectionEdge, StepOutcome, StepPlace, Subject,
    Through,
};
use verbatim_protocol::peer::{AppFailure, FailureCode};
use verbatim_protocol::peer::{MsaaNodeRef, NodeRef, TextNodeRef};
use verbatim_windows_calls::api::msaa::Ia2Call;
use verbatim_windows_calls::api::msaa::numbers::role;

/// A classic edit control's window.
const EDIT: WindowHandle = WindowHandle::of::<52>();

/// Its client object, at its window's event ids.
const CLIENT: MsaaIds = MsaaIds {
    window: EDIT,
    object: objid::CLIENT,
    child: 0,
};

/// Three lines, each break the control's `\r\n`, the caret on the second.
fn three() -> Edit<'static> {
    Edit {
        text: "one\r\ntwo\r\nend",
        lines: &[0, 5, 10],
        selection: (6, 6),
        object: el("edit"),
        protected: false,
    }
}

/// Scripts the fetch of the object at `ids` in a window of `class`, held
/// at its event ids, and its placing.
fn fetches(script: &mut Script, ids: MsaaIds, class: &str) {
    script.object(ids, Ok::<_, CallError>(el("edit")));
    script.object_window(el("edit"), Ok::<_, CallError>(EDIT));
    let held = HeldIds {
        event: Some(ids.event_ids()),
        held_child: 0,
    };
    script.object_ids(el("edit"), held);
    place(script, (EDIT, class, NOTEPAD), true);
}

/// The object at `ids`, read with no property.
fn object(ids: MsaaIds) -> Op {
    let subject: Subject<NodeRef> = Subject::<MsaaNodeRef>::event(ids, Redirect::No).into();
    read(subject, Vec::new())
}

/// The object the batch's first step read, as a text's subject.
fn first() -> Subject<TextNodeRef> {
    Subject::earlier(Earlier::fixture(StepPlace(0), None))
}

fn read_unit(at: Point, unit: TextUnit) -> Op {
    Op::ReadText(BatchStep::boxed(ReadText {
        subject: first(),
        at,
        movement: None,
        unit,
        count: 1,
        whole: false,
        trim: false,
        char_offset: true,
    }))
}

fn compare(point: Point, than: Point) -> Op {
    Op::ComparePoints(BatchStep::boxed(ComparePoints {
        subject: first(),
        point,
        than,
    }))
}

/// The caret's line of a classic edit control, read by its messages: the
/// caret is the selection's start, its selection held as the baseline,
/// and the line runs through its break.
#[test]
fn a_classic_edits_caret_line_is_read_by_its_messages() {
    let mut reader = Reader::new();
    let script = reader.script();
    fetches(script, CLIENT, "Edit");
    script.edit(EDIT, &three());
    let at_caret = Point::Of(StepPlace(1), PointOf::Caret);
    let outcomes = reader.ask(vec![
        object(CLIENT),
        caret(first()),
        read_unit(at_caret, TextUnit::Line),
    ]);
    let [
        StepOutcome::Done(Done::Read(_)),
        StepOutcome::Done(Done::Caret(caret)),
        StepOutcome::Done(Done::ReadText(line)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert_eq!(
        (caret.selection.is_none(), caret.char_offset),
        (true, Some(6))
    );
    assert_eq!(caret.offsets, None);
    let chunk = line.chunks.first();
    assert_eq!((chunk.text(), chunk.offset()), ("two\r\n", 1));
    assert_eq!(line.char_offset, Some(5));
}

/// The character offsets of a caret and a line after a surrogate pair count
/// it once, as UI Automation's source counts code points, though the
/// control's offsets count it as two UTF-16 units.
#[test]
fn a_classic_edits_character_offsets_count_a_surrogate_pair_once() {
    let mut reader = Reader::new();
    let script = reader.script();
    fetches(script, CLIENT, "Edit");
    let edit = Edit {
        text: "\u{1F600}\r\nab",
        lines: &[0, 4],
        selection: (5, 5),
        object: el("edit"),
        protected: false,
    };
    script.edit(EDIT, &edit);
    let at_caret = Point::Of(StepPlace(1), PointOf::Caret);
    let outcomes = reader.ask(vec![
        object(CLIENT),
        caret(first()),
        read_unit(at_caret, TextUnit::Line),
    ]);
    let [
        StepOutcome::Done(Done::Read(_)),
        StepOutcome::Done(Done::Caret(caret)),
        StepOutcome::Done(Done::ReadText(line)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert_eq!((caret.char_offset, line.char_offset), (Some(4), Some(3)));
}

/// The document and a word at the text's end: the whole text, and an
/// empty word, as NVDA's `expand` leaves a word there
/// (`textInfos/offsets.py` 714 to 722).
#[test]
fn a_classic_edits_document_and_word_at_its_end() {
    let mut reader = Reader::new();
    let script = reader.script();
    fetches(script, CLIENT, "Edit");
    script.edit(EDIT, &three());
    let outcomes = reader.ask(vec![
        object(CLIENT),
        read_unit(Point::End, TextUnit::Document),
        read_unit(Point::End, TextUnit::Word),
    ]);
    let [
        _,
        StepOutcome::Done(Done::ReadText(document)),
        StepOutcome::Done(Done::ReadText(word)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    let document = document.chunks.first();
    assert_eq!(
        (document.text(), document.offset()),
        ("one\r\ntwo\r\nend", 13)
    );
    assert_eq!(word.chunks.first().text(), "");
}

/// Points of an edit control are compared as offsets, with no message:
/// a held point against the baseline an earlier request kept.
#[test]
fn a_classic_edits_points_are_compared_with_no_message() {
    let mut reader = Reader::new();
    let script = reader.script();
    fetches(script, CLIENT, "Edit");
    script.edit(
        EDIT,
        &Edit {
            selection: (2, 5),
            ..three()
        },
    );
    let outcomes = reader.ask(vec![object(CLIENT), caret(first())]);
    let [_, StepOutcome::Done(Done::Caret(kept))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let selection = kept.selection.as_ref().expect("a selection");
    let baseline = |end| Point::Baseline {
        baseline: kept.held.clone(),
        end,
    };
    let held = |anchor: &verbatim_protocol::peer::ReaderRef<_>| Point::Held {
        anchor: anchor.clone(),
        offset: 0,
    };
    let counts = |reader: &mut Reader| {
        let counts = reader.worker.platform.take_counts();
        (counts.msaa, counts.window_messages)
    };
    counts(&mut reader);
    reader.ask(vec![object(CLIENT)]);
    let object_alone = counts(&mut reader);
    let outcomes = reader.ask(vec![
        object(CLIENT),
        compare(held(&kept.caret), baseline(SelectionEdge::Start)),
        compare(held(&selection.end), baseline(SelectionEdge::Start)),
        compare(held(&selection.end), baseline(SelectionEdge::End)),
        compare(Point::Start, baseline(SelectionEdge::End)),
    ]);
    assert_eq!(
        format!("{:?}", &outcomes[1..]),
        "[Done(ComparePoints(Same)), Done(ComparePoints(After)), Done(ComparePoints(Same)), \
         Done(ComparePoints(Before))]"
    );
    assert_eq!(counts(&mut reader), object_alone);
}

/// A held point is as many UTF-16 units past its chunk's start as the text
/// before it takes, here two for a character of four bytes; and a
/// range through the character at its later end is the same whichever end is
/// named first, as UI Automation's is.
#[test]
fn a_classic_edits_held_points_make_a_range_from_either_end() {
    let mut reader = Reader::new();
    let script = reader.script();
    fetches(script, CLIENT, "Edit");
    let edit = Edit {
        text: "ab\r\nx\u{1F600}yz",
        lines: &[0, 4],
        selection: (4, 4),
        ..three()
    };
    script.edit(EDIT, &edit);
    let line = read_unit(Point::Of(StepPlace(1), PointOf::Caret), TextUnit::Line);
    let outcomes = reader.ask(vec![object(CLIENT), caret(first()), line]);
    let [_, _, StepOutcome::Done(Done::ReadText(line))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    // The line's bytes: "x" at 0, the emoji from 1, "y" at 5, "z" at 6.
    let held = |offset| Point::Held {
        anchor: line.chunks.first().start().clone(),
        offset,
    };
    let range = |(start, past_start), (end, past_end)| {
        Op::ReadRange(BatchStep::boxed(ReadRange {
            subject: first(),
            start: held(start),
            end: held(end),
            through: Some(Through {
                start: held(past_start),
                end: held(past_end),
            }),
            trim: false,
        }))
    };
    let outcomes = reader.ask(vec![
        object(CLIENT),
        range((1, 5), (5, 6)),
        range((5, 6), (1, 5)),
        range((5, 6), (5, 6)),
    ]);
    let read = outcomes.iter().skip(1).map(|outcome| match outcome {
        StepOutcome::Done(Done::ReadRange(read)) => read.text.as_str(),
        _ => panic!("{outcome:?}"),
    });
    assert_eq!(read.collect::<Vec<_>>(), ["\u{1F600}y", "\u{1F600}y", "y"]);
}

/// The edit source answers only a plain MSAA object that is its `Edit`
/// window's client object: a rich edit's, an object at another child, and
/// an `IAccessible2` object have no text by it.
#[test]
fn only_an_edit_windows_client_object_has_its_text() {
    let child = MsaaIds { child: 3, ..CLIENT };
    for (ids, class, ia2) in [
        (CLIENT, "RICHEDIT50W", false),
        (child, "Edit", false),
        (CLIENT, "Edit", true),
    ] {
        let mut reader = Reader::new();
        let script = reader.script();
        fetches(script, ids, class);
        if ia2 {
            script.ia2(el("edit"), Ok(Some(el("edit"))));
        }
        let outcomes = reader.ask(vec![object(ids), caret(first())]);
        assert_eq!(
            format!("{:?}", outcomes.get(1)),
            "Some(Refused(NoText))",
            "{class} at {ids:?}, IAccessible2 {ia2}"
        );
    }
}

/// Moving a point is not the edit source's yet, nor a sentence.
#[test]
fn a_classic_edit_refuses_what_it_does_not_answer_yet() {
    let mut reader = Reader::new();
    let script = reader.script();
    fetches(script, CLIENT, "Edit");
    let moved = Op::Move(BatchStep::boxed(Move {
        subject: first(),
        at: Point::Start,
        movement: TextMovement {
            unit: TextUnit::Line,
            count: 1,
        },
        char_offset: false,
    }));
    let outcomes = reader.ask(vec![
        object(CLIENT),
        moved,
        read_unit(Point::Start, TextUnit::Sentence),
    ]);
    assert_eq!(
        format!("{:?}", &outcomes[1..]),
        "[Refused(Unsupported), Refused(Unsupported)]"
    );
}

/// A selection that changed is not there where the control goes after its caret
/// was read: its text is never taken for an empty one.
#[test]
fn a_classic_edit_gone_after_its_caret_has_no_changed_selection() {
    let mut reader = Reader::new();
    let script = reader.script();
    fetches(script, CLIENT, "Edit");
    script.edit_selection(EDIT, Ok((0, 3)));
    // The first read of the text, in place of the control's own.
    script.window_text(EDIT, 13, Err(CallError::Gone(GoneBy::Check)));
    script.edit(EDIT, &three());
    let at = || {
        Op::from(Caret {
            subject: first(),
            char_offset: false,
        })
    };
    let compare = Op::from(CompareSelection {
        subject: first(),
        before: Before::SelectionOf(StepPlace(1)),
        after: StepPlace(2),
        whole: true,
    });
    let outcomes = reader.ask(vec![object(CLIENT), at(), at(), compare]);
    assert_eq!(format!("{:?}", outcomes.get(3)), "Some(NotThere(Object))");
}

/// An `IAccessible2` client object takes none of its window class's
/// behaviour (`NVDAObjects/IAccessible/__init__.py` 765): a multi-line edit
/// window's gives it no multi-line state.
#[test]
fn an_ia2_client_object_takes_no_window_class_behaviour() {
    for ia2 in [false, true] {
        let mut reader = Reader::new();
        let script = reader.script();
        script.object(CLIENT, Ok::<_, CallError>(el("edit")));
        script.object_window(el("edit"), Ok::<_, CallError>(EDIT));
        let held = HeldIds {
            event: Some(CLIENT.event_ids()),
            held_child: 0,
        };
        script.object_ids(el("edit"), held);
        let mut facts = facts("Edit", NOTEPAD).expect("its facts");
        facts.style = verbatim_window_facts::Style(0x4);
        script.window(EDIT, Some(facts));
        script.ancestor(EDIT, Ancestor::Root, Some(NOTEPAD_TOP));
        script.ancestor(EDIT, Ancestor::RootOwner, Some(NOTEPAD_TOP));
        script.program(NOTEPAD, notepad());
        script.desktop(Some(DESKTOP));
        if ia2 {
            let ia2 = el("edit's ia2");
            script.ia2(el("edit"), Ok(Some(ia2)));
            script.ia2_answers(Ia2Call::Role { object: ia2 }, Ok(role::TEXT));
            script.ia2_answers(Ia2Call::States { object: ia2 }, Ok(0));
        } else {
            script.field(el("edit"), Field::Role, Ok(Value::I4(role::TEXT)));
        }
        script.field(el("edit"), Field::State, Ok(Value::I4(0)));
        let subject: Subject<NodeRef> = Subject::<MsaaNodeRef>::event(CLIENT, Redirect::No).into();
        let outcomes = reader.ask(vec![read(subject, vec![PropertyId::States])]);
        let [StepOutcome::Done(Done::Read(read))] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        let states = match read.values.0.as_slice() {
            [
                PropertyRead {
                    value: Ok(Some(PropertyValue::States(states))),
                    ..
                },
            ] => *states,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            states.contains(State::Multiline),
            !ia2,
            "IAccessible2 {ia2}"
        );
    }
}

/// A send the gate refuses, its worker abandoned, ends the run with no
/// answer for its step (ADR 0005, "Calls that reach another application"); a send
/// that fails in the application fails its step with the code, and one that
/// finds the window gone, that the step's object is not there.
#[test]
fn a_refused_send_ends_the_run_and_a_failed_one_fails_its_step() {
    let mut reader = Reader::new();
    let script = reader.script();
    fetches(script, CLIENT, "Edit");
    // The object's fetch and placing make three counted calls, and
    // `EM_GETSEL` is the fourth.
    script.refuse_from(3);
    let outcome = reader.outcome(vec![object(CLIENT), caret(first())], None);
    let Progress::Abandoned(run) = outcome else {
        panic!("{outcome:?}");
    };
    let outcomes = run.finish();
    assert!(
        matches!(outcomes.as_slice(), [StepOutcome::Done(Done::Read(_))]),
        "{outcomes:?}"
    );
    let code = FailureCode::try_from(0x8000_4005_u32.cast_signed()).expect("a failure");
    for (error, answer) in [
        (
            CallError::Failed(AppFailure::Code(code)),
            "Some(Failed(Call(Code(E_FAIL (0x80004005)))))",
        ),
        (CallError::Gone(GoneBy::Check), "Some(NotThere(Object))"),
    ] {
        let mut reader = Reader::new();
        let script = reader.script();
        fetches(script, CLIENT, "Edit");
        script.edit_selection(EDIT, Err(error));
        let outcomes = reader.ask(vec![object(CLIENT), caret(first())]);
        assert_eq!(format!("{:?}", outcomes.get(1)), answer);
    }
}

/// A focus's text as its announcement reads it (the caret, the selection's
/// text and the caret's line, Core's `Cx::focus_text`), the line with its
/// character offset when `char_offset`.
fn focus_text(char_offset: bool) -> Vec<Op> {
    let of = |point| Point::Of(StepPlace(1), point);
    let caret = Op::Caret(BatchStep::boxed(verbatim_protocol::peer::batch::Caret {
        subject: first(),
        char_offset: false,
    }));
    let range = Op::ReadRange(BatchStep::boxed(ReadRange {
        subject: first(),
        start: of(PointOf::SelectionStart),
        end: of(PointOf::SelectionEnd),
        through: None,
        trim: false,
    }));
    let line = Op::ReadText(BatchStep::boxed(ReadText {
        subject: first(),
        at: of(PointOf::Caret),
        movement: None,
        unit: TextUnit::Line,
        count: 1,
        whole: false,
        trim: false,
        char_offset,
    }));
    vec![object(CLIENT), caret, range, line]
}

/// The selection's text and the caret's line of the steps `steps` over
/// `edit`, and their `accState` reads and window messages past the
/// object's own.
fn focus_sends(edit: &Edit<'_>, steps: Vec<Op>) -> ((String, String), (u32, u32)) {
    let counts = |steps: Vec<Op>, text: Option<&Edit<'_>>| {
        let mut reader = Reader::new();
        let script = reader.script();
        fetches(script, CLIENT, "Edit");
        if let Some(edit) = text {
            script.edit(EDIT, edit);
        }
        let outcomes = reader.ask(steps);
        (outcomes, reader.worker.platform.take_counts())
    };
    let (_, object_alone) = counts(vec![object(CLIENT)], None);
    let (outcomes, with_text) = counts(steps, Some(edit));
    let [
        StepOutcome::Done(Done::Read(_)),
        StepOutcome::Done(Done::Caret(_)),
        StepOutcome::Done(Done::ReadRange(range)),
        StepOutcome::Done(Done::ReadText(line)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    (
        (range.text.clone(), line.chunks.first().text().to_owned()),
        (
            with_text.msaa - object_alone.msaa,
            with_text.window_messages - object_alone.window_messages,
        ),
    )
}

/// A focus's text with nothing selected reads the control's `accState`
/// once, as NVDA's property cache reads it once per core pass, and no
/// whole text: the empty range reads nothing, and the line is read by
/// itself, where NVDA's read costs 18 sends.
#[test]
fn a_focus_texts_read_with_nothing_selected_reads_no_whole_text() {
    let (texts, sends) = focus_sends(&three(), focus_text(false));
    assert_eq!(texts, (String::new(), "two\r\n".to_owned()));
    // `EM_GETSEL`; the line's `EM_LINEFROMCHAR`, `EM_LINEINDEX`,
    // `EM_LINELENGTH`, its walk's `WM_GETTEXTLENGTH` and three
    // `EM_LINEFROMCHAR`, and its `EM_GETLINE`.
    assert_eq!(sends, (1, 9));
}

/// A focus's text with a selection across lines reads the whole text
/// once, for the selection, the line's character offset and the line
/// alike, as NVDA's property cache reads `windowText` once per core pass
/// (`NVDAObjects/__init__.py` 235): the line is sliced from it, with no
/// `EM_GETLINE`.
#[test]
fn a_focus_texts_read_of_a_selection_reads_the_whole_text_once() {
    let edit = Edit {
        selection: (2, 7),
        ..three()
    };
    let (texts, sends) = focus_sends(&edit, focus_text(true));
    assert_eq!(texts, ("e\r\ntw".to_owned(), "one\r\n".to_owned()));
    // `EM_GETSEL`; the selection's `WM_GETTEXTLENGTH` and `WM_GETTEXT`;
    // the line's `EM_LINEFROMCHAR`, `EM_LINEINDEX`, `EM_LINELENGTH`, its
    // walk's `WM_GETTEXTLENGTH` and three `EM_LINEFROMCHAR`.
    assert_eq!(sends, (1, 10));
}

/// A caret pass, as the caret wait asks it (the caret, its two comparisons
/// with the baseline and the caret's line, `commands_and_events::caret`'s pass),
/// reads the line by itself, with no whole text, so its sends are the same
/// for a line in a text of 13 units and one of 5,010.
#[test]
fn a_caret_pass_reads_no_whole_text() {
    let long = format!("{}\r\ntwo\r\nend", "x".repeat(5_000));
    let texts = [
        three(),
        Edit {
            text: &long,
            lines: &[0, 5_002, 5_007],
            selection: (5_003, 5_003),
            ..three()
        },
    ];
    for edit in &texts {
        let (line, sends) = caret_pass(edit);
        assert_eq!(line, "two\r\n");
        // `EM_GETSEL`, the line's seven sends of NVDA's rule and its
        // `EM_GETLINE`, and the states once; the comparisons send nothing.
        assert_eq!(sends, (1, 9), "{} units", edit.text.len());
    }
}

/// The caret's line of a caret pass over `edit`, and the pass's `accState`
/// reads and window messages past the object's own.
fn caret_pass(edit: &Edit<'_>) -> (String, (u32, u32)) {
    let mut reader = Reader::new();
    let script = reader.script();
    fetches(script, CLIENT, "Edit");
    script.edit(EDIT, edit);
    let caret = || {
        Op::Caret(BatchStep::boxed(verbatim_protocol::peer::batch::Caret {
            subject: first(),
            char_offset: false,
        }))
    };
    let outcomes = reader.ask(vec![object(CLIENT), caret()]);
    let [_, StepOutcome::Done(Done::Caret(kept))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let baseline = |end| Point::Baseline {
        baseline: kept.held.clone(),
        end,
    };
    let of = |point| Point::Of(StepPlace(1), point);
    let line = Op::ReadText(BatchStep::boxed(ReadText {
        subject: first(),
        at: of(PointOf::Caret),
        movement: None,
        unit: TextUnit::Line,
        count: 1,
        whole: false,
        trim: false,
        char_offset: false,
    }));
    reader.worker.platform.take_counts();
    let outcomes = reader.ask(vec![
        object(CLIENT),
        caret(),
        compare(of(PointOf::SelectionStart), baseline(SelectionEdge::Start)),
        compare(of(PointOf::SelectionEnd), baseline(SelectionEdge::End)),
        line,
    ]);
    let pass = reader.worker.platform.take_counts();
    let [.., StepOutcome::Done(Done::ReadText(line))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let line = line.chunks.first().text().to_owned();
    reader.ask(vec![object(CLIENT)]);
    let object_alone = reader.worker.platform.take_counts();
    (
        line,
        (
            pass.msaa - object_alone.msaa,
            pass.window_messages - object_alone.window_messages,
        ),
    )
}
