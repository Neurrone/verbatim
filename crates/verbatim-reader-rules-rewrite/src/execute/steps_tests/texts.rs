//! What the steps over a text answer.

use super::super::calls_tests::{DESKTOP, Reader, node, read};
use super::{OWN, caret, element, focus, focuses_document, moved, read_first, read_text, units};
use crate::platform::{Ancestor, Condition, TextLength};
use crate::platform::{CallError, Value, WindowFacts};
use crate::scripted::{Script, el, most};
use crate::values::uia::{CULTURE, NATIVE_WINDOW};
use verbatim_model::ThreadId;
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, TextMovement, TextUnit, WindowHandle};
use verbatim_protocol::peer::batch::{
    BatchStep, Done, Earlier, Move, Op, Point, PointOf, ReaderChunks, Select, StepOutcome,
    StepPlace, Subject, Visible,
};
use verbatim_protocol::peer::walk::StepMove;
use verbatim_protocol::peer::walk_answers::ReaderPathAnswer;
use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program};
use verbatim_protocol::peer::{CoreRef, Time, UiaNode};
use verbatim_windows_calls::api::uia::ConditionValue;
use verbatim_windows_calls::api::uia::{Endpoint, TextUnit as UiaTextUnit, TreeStep};

/// The lines of a text read.
fn texts(chunks: &ReaderChunks) -> Vec<&str> {
    let texts = chunks.chunks.iter().map(|chunk| chunk.text.as_str());
    texts.collect()
}

/// Scripts the calls of a caret key's text read of Notepad's document,
/// the line at its caret answering `line`.
fn scripts_the_line_at_the_caret(script: &mut Script, line: &'static str) {
    focuses_document(script, true, &[]);
    script.refresh(el("document"), OWN, Ok::<_, CallError>(el("document")));
    script.selection(
        el("document"),
        Ok::<_, CallError>(Some(vec![el("rdocument_0_0")])),
    );
    script.compare(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::End,
        el("rdocument_0_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.compare(
        el("rdocument_0_0"),
        Endpoint::Start,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.text(
        el("rdocument_0_0"),
        TextLength::Whole,
        Ok::<_, CallError>(units("")),
    );
    script.expand(
        el("rdocument_0_0"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_0_8")),
    );
    script.set_end(
        el("rdocument_0_8"),
        Endpoint::End,
        el("rdocument_0_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.text(
        el("rdocument_0_0"),
        most(65536),
        Ok::<_, CallError>(units("")),
    );
    script.text(
        el("rdocument_0_8"),
        most(65537),
        Ok::<_, CallError>(units(line)),
    );
    script.attribute(
        el("rdocument_0_8"),
        CULTURE,
        Ok::<_, CallError>(Value::I4(2057)),
    );
    script.locale(2057, Some("en-GB"));
    script.set_end(
        el("rdocument_0_8"),
        Endpoint::Start,
        el("rdocument_0_8"),
        Endpoint::End,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
}

/// A caret key's text read: the focus, its caret at the text's start, and
/// the line at the caret, read from the line's start
/// (`nvda/source/editableText.py`, `_caretMovementScriptHelper`, which
/// speaks the line at the caret).
#[test]
fn the_line_at_the_caret_is_read_from_the_lines_start() {
    let mut reader = Reader::new();
    scripts_the_line_at_the_caret(reader.script(), "one two\r");
    let first = StepPlace(0);
    let line = read_text(
        Subject::earlier(Earlier::fixture(first, None)),
        Point::Of(StepPlace(1), PointOf::Caret),
    );
    let outcomes = reader.ask(vec![
        focus(),
        caret(Subject::earlier(Earlier::fixture(first, None))),
        line,
    ]);
    let [
        StepOutcome::Done(Done::Read(_)),
        StepOutcome::Done(Done::Caret(start)),
        StepOutcome::Done(Done::ReadText(line)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert_eq!(start.char_offset, Some(0));
    assert_eq!(texts(line), ["one two\r"]);
}

/// A terminal's line is read without the spaces at its end, with its
/// length padded, as the terminal reading compares rows by their padded length.
#[test]
fn a_trimmed_read_takes_the_spaces_from_its_lines_ends() {
    let mut reader = Reader::new();
    scripts_the_line_at_the_caret(reader.script(), "one two   ");
    let first = StepPlace(0);
    let Op::ReadText(mut line) = read_text(
        Subject::earlier(Earlier::fixture(first, None)),
        Point::Of(StepPlace(1), PointOf::Caret),
    ) else {
        unreachable!("a text read");
    };
    line.trim = true;
    let outcomes = reader.ask(vec![
        focus(),
        caret(Subject::earlier(Earlier::fixture(first, None))),
        Op::ReadText(line),
    ]);
    let [_, _, StepOutcome::Done(Done::ReadText(line))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(texts(line), ["one two"]);
    assert_eq!(line.padded, Some(vec![(1, 10)]));
}

/// A review key reads on from the point Core holds: from four characters
/// into the first line, the next word starts the second line, whose text
/// is read (`nvda/source/globalCommands.py`, the review cursor's
/// `script_review_nextWord`, and `nvda/source/textInfos/__init__.py`).
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scripted call per line, each a call the step makes"
)]
fn a_review_key_reads_on_from_the_point_core_holds() {
    let mut reader = Reader::new();
    focuses_document(reader.script(), true, &[NATIVE_WINDOW]);
    let asked = reader.ask(vec![focus()]);
    let [StepOutcome::Done(focused)] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    let node = node(focused);
    let script = reader.script();
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::End,
        el("rdocument_0_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.expand(
        el("rdocument_0_0"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_0_8")),
    );
    script.set_end(
        el("rdocument_0_8"),
        Endpoint::End,
        el("rdocument_0_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.text(
        el("rdocument_0_0"),
        most(65536),
        Ok::<_, CallError>(units("")),
    );
    script.text(
        el("rdocument_0_8"),
        most(65537),
        Ok::<_, CallError>(units("one two\r")),
    );
    script.attribute(
        el("rdocument_0_8"),
        CULTURE,
        Ok::<_, CallError>(Value::I4(2057)),
    );
    script.locale(2057, Some("en-GB"));
    script.set_end(
        el("rdocument_0_8"),
        Endpoint::Start,
        el("rdocument_0_8"),
        Endpoint::End,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    let outcomes = reader.ask(vec![read_text(element(&node), Point::Start)]);
    let [StepOutcome::Done(Done::ReadText(line))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let start = line.chunks.first().start.clone();
    let script = reader.script();
    script.extend(
        el("rdocument_0_0"),
        4,
        Ok::<_, CallError>(el("rdocument_0_4")),
    );
    script.text(
        el("rdocument_0_4"),
        most(5),
        Ok::<_, CallError>(units("one ")),
    );
    script.set_end(
        el("rdocument_0_4"),
        Endpoint::Start,
        el("rdocument_0_4"),
        Endpoint::End,
        Ok::<_, CallError>(el("rdocument_4_4")),
    );
    script.expand(
        el("rdocument_4_4"),
        UiaTextUnit::Word,
        Ok::<_, CallError>(el("rdocument_4_8")),
    );
    script.set_end(
        el("rdocument_4_8"),
        Endpoint::End,
        el("rdocument_4_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_4_4")),
    );
    script.move_by(
        el("rdocument_4_4"),
        UiaTextUnit::Word,
        1,
        Ok::<_, CallError>((el("rdocument_8_8"), 1)),
    );
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::End,
        el("rdocument_0_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.compare(
        el("rdocument_0_0"),
        Endpoint::Start,
        el("rdocument_8_8"),
        Endpoint::Start,
        Ok::<_, CallError>(-8_i64),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_8_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_8")),
    );
    script.text(
        el("rdocument_0_8"),
        TextLength::Whole,
        Ok::<_, CallError>(units("one two\r")),
    );
    script.expand(
        el("rdocument_8_8"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_8_16")),
    );
    script.set_end(
        el("rdocument_8_16"),
        Endpoint::End,
        el("rdocument_8_16"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    script.set_end(
        el("rdocument_8_8"),
        Endpoint::End,
        el("rdocument_8_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    script.text(
        el("rdocument_8_8"),
        most(65536),
        Ok::<_, CallError>(units("")),
    );
    script.text(
        el("rdocument_8_16"),
        most(65537),
        Ok::<_, CallError>(units("red fox\r")),
    );
    script.attribute(
        el("rdocument_8_16"),
        CULTURE,
        Ok::<_, CallError>(Value::I4(2057)),
    );
    script.locale(2057, Some("en-GB"));
    script.set_end(
        el("rdocument_8_16"),
        Endpoint::Start,
        el("rdocument_8_16"),
        Endpoint::End,
        Ok::<_, CallError>(el("rdocument_16_16")),
    );
    let next_word = Op::Move(BatchStep::boxed(Move {
        subject: element(&node),
        at: Point::Held {
            anchor: start,
            offset: 4,
        },
        movement: TextMovement {
            unit: TextUnit::Word,
            count: 1,
        },
        char_offset: true,
    }));
    let moved = Point::Of(StepPlace(0), PointOf::Moved);
    let outcomes = reader.ask(vec![next_word, read_text(element(&node), moved)]);
    let [
        StepOutcome::Done(Done::Move(moved)),
        StepOutcome::Done(Done::ReadText(line)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert_eq!((moved.moved, moved.char_offset), (1, Some(8)));
    assert_eq!(texts(line), ["red fox\r"]);
}

/// Say all reads lines ahead to the text's end, its last line marked so,
/// and moves the caret to a line it read
/// (`nvda/source/speech/sayAll.py`, `_TextReader`).
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scripted call per line, each a call the step makes"
)]
fn say_all_reads_lines_ahead_and_moves_the_caret() {
    let mut reader = Reader::new();
    focuses_document(reader.script(), true, &[NATIVE_WINDOW]);
    let asked = reader.ask(vec![focus()]);
    let [StepOutcome::Done(focused)] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    let node = node(focused);
    let script = reader.script();
    script.document(
        el("document"),
        Ok::<_, CallError>(Some(el("rdocument_0_20"))),
    );
    script.set_end(
        el("rdocument_0_20"),
        Endpoint::End,
        el("rdocument_0_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.expand(
        el("rdocument_0_0"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_0_8")),
    );
    script.set_end(
        el("rdocument_0_8"),
        Endpoint::End,
        el("rdocument_0_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.text(
        el("rdocument_0_0"),
        most(65536),
        Ok::<_, CallError>(units("")),
    );
    script.text(
        el("rdocument_0_8"),
        most(65537),
        Ok::<_, CallError>(units("one two\r")),
    );
    script.attribute(
        el("rdocument_0_8"),
        CULTURE,
        Ok::<_, CallError>(Value::I4(2057)),
    );
    script.locale(2057, Some("en-GB"));
    script.expand(
        el("rdocument_0_0"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_0_8")),
    );
    script.set_end(
        el("rdocument_0_8"),
        Endpoint::End,
        el("rdocument_0_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_0")),
    );
    script.move_by(
        el("rdocument_0_0"),
        UiaTextUnit::Line,
        1,
        Ok::<_, CallError>((el("rdocument_8_8"), 1)),
    );
    script.expand(
        el("rdocument_8_8"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_8_16")),
    );
    script.set_end(
        el("rdocument_8_16"),
        Endpoint::End,
        el("rdocument_8_16"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    script.set_end(
        el("rdocument_8_8"),
        Endpoint::End,
        el("rdocument_8_8"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    script.text(
        el("rdocument_8_8"),
        most(65536),
        Ok::<_, CallError>(units("")),
    );
    script.text(
        el("rdocument_8_16"),
        most(65537),
        Ok::<_, CallError>(units("red fox\r")),
    );
    script.attribute(
        el("rdocument_8_16"),
        CULTURE,
        Ok::<_, CallError>(Value::I4(2057)),
    );
    script.locale(2057, Some("en-GB"));
    script.expand(
        el("rdocument_8_8"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_8_16")),
    );
    script.set_end(
        el("rdocument_8_16"),
        Endpoint::End,
        el("rdocument_8_16"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    script.move_by(
        el("rdocument_8_8"),
        UiaTextUnit::Line,
        1,
        Ok::<_, CallError>((el("rdocument_16_16"), 1)),
    );
    script.expand(
        el("rdocument_16_16"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_16_20")),
    );
    script.set_end(
        el("rdocument_16_20"),
        Endpoint::End,
        el("rdocument_16_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_16_16")),
    );
    script.set_end(
        el("rdocument_16_16"),
        Endpoint::End,
        el("rdocument_16_16"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_16_16")),
    );
    script.text(
        el("rdocument_16_16"),
        most(65536),
        Ok::<_, CallError>(units("")),
    );
    script.text(
        el("rdocument_16_20"),
        most(65537),
        Ok::<_, CallError>(units("end\r")),
    );
    script.attribute(
        el("rdocument_16_20"),
        CULTURE,
        Ok::<_, CallError>(Value::I4(2057)),
    );
    script.locale(2057, Some("en-GB"));
    script.expand(
        el("rdocument_16_16"),
        UiaTextUnit::Line,
        Ok::<_, CallError>(el("rdocument_16_20")),
    );
    script.set_end(
        el("rdocument_16_20"),
        Endpoint::End,
        el("rdocument_16_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_16_16")),
    );
    script.move_by(
        el("rdocument_16_16"),
        UiaTextUnit::Line,
        1,
        Ok::<_, CallError>((el("rdocument_16_16"), 0)),
    );
    script.set_end(
        el("rdocument_0_8"),
        Endpoint::Start,
        el("rdocument_0_8"),
        Endpoint::End,
        Ok::<_, CallError>(el("rdocument_8_8")),
    );
    let mut lines = read_text(element(&node), Point::Start);
    if let Op::ReadText(read) = &mut lines {
        read.count = 8;
    }
    let outcomes = reader.ask(vec![lines]);
    let [StepOutcome::Done(Done::ReadText(lines))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(texts(lines), ["one two\r", "red fox\r", "end\r"]);
    let last: Vec<_> = lines.chunks.iter().map(|chunk| chunk.last).collect();
    assert_eq!(last, [false, false, true]);
    let third = lines.chunks.iter().nth(2).expect("a third line");
    let point = Point::Held {
        anchor: third.start.clone(),
        offset: 0,
    };
    let script = reader.script();
    script.compare(
        el("rdocument_16_16"),
        Endpoint::Start,
        el("rdocument_16_16"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.set_end(
        el("rdocument_16_16"),
        Endpoint::End,
        el("rdocument_16_16"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_16_16")),
    );
    script.now(Time(3_100_000));
    script.select(el("rdocument_16_16"), Ok::<_, CallError>(()));
    let select = Op::Select(BatchStep::boxed(Select {
        subject: element(&node),
        start: point.clone(),
        end: point,
        through: None,
    }));
    let outcomes = reader.ask(vec![select]);
    assert_eq!(format!("{outcomes:?}"), "[Done(Select(Time(3100000)))]");
}

/// A terminal's screen is read as the lines it shows, each with its
/// trailing blanks trimmed, and read again as it changes
/// (`nvda/source/NVDAObjects/UIA/winConsoleUIA.py`, the visible ranges'
/// text).
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scripted call per line, each a call the step makes"
)]
fn a_terminals_screen_is_read_as_the_lines_it_shows() {
    let facts = Some(WindowFacts {
        control_id: 0,
        class: "CASCADIA_HOSTING_WINDOW_CLASS".to_owned(),
        process: ServingProcess::Process(Pid::of::<9000>()),
        program: Pid::of::<9000>(),
        thread: ThreadId::new(9004).expect("a thread"),
        visible: true,
        topmost: false,
        style: crate::platform::Style(0),
    });
    let program = Some(Program {
        key: ProcessKey::Run(ProcessRun {
            pid: Pid::of::<9000>(),
            created: 1,
        }),
        name: AppName::of("terminal"),
    });
    let mut reader = Reader::new();
    let script = reader.script();
    script.window(WindowHandle::of::<40>(), facts.clone());
    script.window_element(
        WindowHandle::of::<40>(),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("terminal")),
    );
    script.window(WindowHandle::of::<40>(), facts.clone());
    script.ancestor(
        WindowHandle::of::<40>(),
        Ancestor::Root,
        Some(WindowHandle::of::<40>()),
    );
    script.ancestor(
        WindowHandle::of::<40>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<40>()),
    );
    script.program(Pid::of::<9000>(), program);
    script.desktop(Some(DESKTOP));
    script.refresh(
        el("terminal"),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(el("terminal")),
    );
    script.walk(
        el("terminal"),
        TreeStep::FirstChild,
        &Condition::Raw,
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("screen"))),
    );
    script.caches("screen", NATIVE_WINDOW, &Value::I4(0));
    script.walk(
        el("screen"),
        TreeStep::Normalize,
        &Condition::Not(Box::new(Condition::Property(
            NATIVE_WINDOW,
            ConditionValue::I4(0),
        ))),
        &[NATIVE_WINDOW],
        Ok::<_, CallError>(Some(el("terminal"))),
    );
    script.caches("terminal", NATIVE_WINDOW, &Value::I4(40));
    script.window(WindowHandle::of::<40>(), facts);
    script.ancestor(
        WindowHandle::of::<40>(),
        Ancestor::Root,
        Some(WindowHandle::of::<40>()),
    );
    script.ancestor(
        WindowHandle::of::<40>(),
        Ancestor::RootOwner,
        Some(WindowHandle::of::<40>()),
    );
    script.desktop(Some(WindowHandle::of::<10>()));

    let window = read(
        Subject::<CoreRef<UiaNode>>::window(WindowHandle::of::<40>()).into(),
        Vec::new(),
    );
    let child = moved(read_first(), StepMove::FirstChild, &[]);
    let outcomes = reader.ask(vec![window, child]);
    let [
        _,
        StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Node(screen))),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    let visible = || {
        Op::Visible(BatchStep::boxed(Visible {
            subject: element(&screen.node),
        }))
    };
    let script = reader.script();
    script.visible(
        el("screen"),
        Ok::<_, CallError>(Some(vec![el("rscreen_0_24")])),
    );
    script.set_end(
        el("rscreen_0_24"),
        Endpoint::End,
        el("rscreen_0_24"),
        Endpoint::End,
        Ok::<_, CallError>(el("rscreen_0_24")),
    );
    script.document(el("screen"), Ok::<_, CallError>(Some(el("rscreen_0_24"))));
    script.set_end(
        el("rscreen_0_24"),
        Endpoint::End,
        el("rscreen_0_24"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rscreen_0_0")),
    );
    script.set_end(
        el("rscreen_0_24"),
        Endpoint::End,
        el("rscreen_0_24"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rscreen_0_0")),
    );
    script.set_end(
        el("rscreen_0_24"),
        Endpoint::Start,
        el("rscreen_0_24"),
        Endpoint::End,
        Ok::<_, CallError>(el("rscreen_24_24")),
    );
    script.compare(
        el("rscreen_0_0"),
        Endpoint::Start,
        el("rscreen_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.text(
        el("rscreen_0_24"),
        most(1_048_577),
        Ok::<_, CallError>(units("PS> dir   \r\nfruit     \r\n")),
    );
    let outcomes = reader.ask(vec![visible()]);
    let [StepOutcome::Done(Done::Visible(shown))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(shown.text, "PS> dir\r\nfruit\r\n");
    assert!(shown.at_text_start);
    let script = reader.script();
    script.visible(
        el("screen"),
        Ok::<_, CallError>(Some(vec![el("rscreen_0_36")])),
    );
    script.set_end(
        el("rscreen_0_36"),
        Endpoint::End,
        el("rscreen_0_36"),
        Endpoint::End,
        Ok::<_, CallError>(el("rscreen_0_36")),
    );
    script.document(el("screen"), Ok::<_, CallError>(Some(el("rscreen_0_36"))));
    script.set_end(
        el("rscreen_0_36"),
        Endpoint::End,
        el("rscreen_0_36"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rscreen_0_0")),
    );
    script.set_end(
        el("rscreen_0_36"),
        Endpoint::End,
        el("rscreen_0_36"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rscreen_0_0")),
    );
    script.set_end(
        el("rscreen_0_36"),
        Endpoint::Start,
        el("rscreen_0_36"),
        Endpoint::End,
        Ok::<_, CallError>(el("rscreen_36_36")),
    );
    script.compare(
        el("rscreen_0_0"),
        Endpoint::Start,
        el("rscreen_0_0"),
        Endpoint::Start,
        Ok::<_, CallError>(0_i64),
    );
    script.text(
        el("rscreen_0_36"),
        most(1_048_577),
        Ok::<_, CallError>(units("PS> dir   \r\nfruit     \r\nveg       \r\n")),
    );
    let outcomes = reader.ask(vec![visible()]);
    let [StepOutcome::Done(Done::Visible(shown))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(shown.text, "PS> dir\r\nfruit\r\nveg\r\n");
}

/// A `ReadRange` by UI Automation's calls reads its range's text whole, so
/// that a range past `MAX_RANGE_BYTES` is cut and counted whole, as NVDA's
/// `UIATextInfo.text` reads it whole and says the count from 512
/// (`speech/speech.py` 1328 to 1334).
#[test]
fn a_ui_automation_range_is_read_whole_and_cut() {
    use verbatim_model::MAX_RANGE_BYTES;
    let mut reader = Reader::new();
    let script = reader.script();
    focuses_document(script, true, &[]);
    script.refresh(el("document"), OWN, Ok::<_, CallError>(el("document")));
    for (end, at) in [
        (Endpoint::End, "rdocument_0_0"),
        (Endpoint::Start, "rdocument_20_20"),
    ] {
        script.document(
            el("document"),
            Ok::<_, CallError>(Some(el("rdocument_0_20"))),
        );
        let other = if end == Endpoint::End {
            Endpoint::Start
        } else {
            Endpoint::End
        };
        script.set_end(
            el("rdocument_0_20"),
            end,
            el("rdocument_0_20"),
            other,
            Ok::<_, CallError>(el(at)),
        );
    }
    script.compare(
        el("rdocument_0_0"),
        Endpoint::Start,
        el("rdocument_20_20"),
        Endpoint::Start,
        Ok::<_, CallError>(-20_i64),
    );
    script.set_end(
        el("rdocument_0_0"),
        Endpoint::End,
        el("rdocument_20_20"),
        Endpoint::Start,
        Ok::<_, CallError>(el("rdocument_0_20")),
    );
    let whole = "a".repeat(2 * MAX_RANGE_BYTES);
    script.text(
        el("rdocument_0_20"),
        TextLength::Whole,
        Ok::<_, CallError>(units(&whole)),
    );
    let range = Op::ReadRange(BatchStep::boxed(
        verbatim_protocol::peer::batch::ReadRange {
            subject: Subject::earlier(Earlier::fixture(StepPlace(0), None)),
            start: Point::Start,
            end: Point::End,
            through: None,
            trim: false,
        },
    ));
    let outcomes = reader.ask(vec![focus(), range]);
    let [_, StepOutcome::Done(Done::ReadRange(read))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(
        (read.text.len(), read.truncated, read.code_points),
        (MAX_RANGE_BYTES, true, 2_097_152)
    );
}
