//! What the steps over a text answer.

use super::super::calls_tests::{DESKTOP, Reader, read};
use super::{caret, element, moved, read_first, read_text, reads};
use crate::platform::{Ancestor, Condition};
use crate::platform::{CallError, Value};
use crate::scripted::{el, window_now};
use crate::values::uia::NATIVE_WINDOW;
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, TextMovement, TextUnit, WindowHandle};
use verbatim_protocol::peer::batch::{
    BatchStep, Done, Move, Op, Point, PointOf, ReadRange, ReaderChunk, ReaderChunks, Select,
    StepOutcome, StepPlace, Subject, Through, Visible,
};
use verbatim_protocol::peer::fixtures::raw_window;
use verbatim_protocol::peer::walk::StepMove;
use verbatim_protocol::peer::walk_answers::ReaderPathAnswer;
use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program};
use verbatim_protocol::peer::{CoreRef, Time, UiaNode};
use verbatim_window_facts::WindowNow;
use verbatim_windows_calls::api::uia::ConditionValue;
use verbatim_windows_calls::api::uia::{TextUnit as UiaTextUnit, TreeStep};

/// The lines of a text read.
fn texts(chunks: &ReaderChunks) -> Vec<&str> {
    let texts = chunks.chunks.iter().map(ReaderChunk::text);
    texts.collect()
}

/// The text of Notepad's document: lines at 0, 8 and 16.
const LINES: &str = "one two\rred fox\rend\r";

/// The line at the caret is read from the line's start, the caret's place in
/// it and both character offsets with it (`nvda/source/editableText.py`,
/// `_caretMovementScriptHelper`). A terminal's is read without the spaces at
/// its end, with its length padded, as the terminal reading compares rows by
/// their padded length.
#[test]
fn the_line_at_the_caret_is_read_whole_or_trimmed() {
    let (mut reader, node) = reads("red fox\rone two   ");
    let script = reader.script();
    let selected = script.span(el("document"), 12, 12);
    script.selection(el("document"), Ok(Some(vec![selected])));
    let line = |trim| {
        let at = Point::Of(StepPlace(0), PointOf::Caret);
        let Op::ReadText(mut line) = read_text(element(&node), at) else {
            unreachable!("a text read");
        };
        line.trim = trim;
        line.char_offset = true;
        Op::ReadText(line)
    };
    let outcomes = reader.ask(vec![caret(element(&node)), line(false), line(true)]);
    let [
        StepOutcome::Done(Done::Caret(at)),
        StepOutcome::Done(Done::ReadText(whole)),
        StepOutcome::Done(Done::ReadText(trimmed)),
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    assert_eq!(at.char_offset, Some(12));
    assert_eq!((texts(whole), &whole.padded), (vec!["one two   "], &None));
    let lengths = Some(vec![(1, 10)]);
    assert_eq!(
        (texts(trimmed), &trimmed.padded),
        (vec!["one two"], &lengths)
    );
    for line in [whole, trimmed] {
        assert_eq!(
            (line.char_offset, line.chunks.first().offset()),
            (Some(8), 4)
        );
    }
}

/// A review key reads on from the point Core holds: from four characters
/// into the first line, the next word starts the second line, whose text
/// is read (`nvda/source/globalCommands.py`, the review cursor's
/// `script_review_nextWord`, and `nvda/source/textInfos/__init__.py`).
#[test]
fn a_review_key_reads_on_from_the_point_core_holds() {
    let (mut reader, node) = reads(LINES);
    let outcomes = reader.ask(vec![read_text(element(&node), Point::Start)]);
    let [StepOutcome::Done(Done::ReadText(line))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let start = line.chunks.first().start().clone();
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

/// A move back that a provider answers with a positive count went back, as
/// NVDA corrects it (`NVDAObjects/UIA/__init__.py`, `UIATextInfo.move`), for
/// a move alone and for a read after a move.
#[test]
fn a_backward_move_answered_with_a_positive_count_went_back() {
    for answered in [-1, 1] {
        let (mut reader, node) = reads(LINES);
        let script = reader.script();
        let (last, second) = (
            script.span(el("document"), 16, 16),
            script.span(el("document"), 8, 8),
        );
        script.move_by(last, UiaTextUnit::Line, -1, Ok((second, answered)));
        let movement = TextMovement {
            unit: TextUnit::Line,
            count: -1,
        };
        let Op::ReadText(mut line) = read_text(element(&node), Point::End) else {
            unreachable!("a text read");
        };
        line.movement = Some(movement);
        let back = Op::Move(BatchStep::boxed(Move {
            subject: element(&node),
            at: Point::End,
            movement,
            char_offset: true,
        }));
        let outcomes = reader.ask(vec![back, Op::ReadText(line)]);
        let [
            StepOutcome::Done(Done::Move(moved)),
            StepOutcome::Done(Done::ReadText(line)),
        ] = outcomes.as_slice()
        else {
            panic!("{outcomes:?}");
        };
        assert_eq!((moved.moved, moved.char_offset), (-1, Some(8)));
        assert_eq!((line.moved, texts(line)), (-1, vec!["red fox\r"]));
    }
}

/// Say all reads lines ahead to the text's end, its last line marked so,
/// and moves the caret to a line it read
/// (`nvda/source/speech/sayAll.py`, `_TextReader`).
#[test]
fn say_all_reads_lines_ahead_and_moves_the_caret() {
    let (mut reader, node) = reads(LINES);
    let mut lines = read_text(element(&node), Point::Start);
    if let Op::ReadText(read) = &mut lines {
        read.count = 8;
    }
    let outcomes = reader.ask(vec![lines]);
    let [StepOutcome::Done(Done::ReadText(lines))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(texts(lines), ["one two\r", "red fox\r", "end\r"]);
    let last: Vec<_> = lines.chunks.iter().map(ReaderChunk::last).collect();
    assert_eq!(last, [false, false, true]);
    let third = lines.chunks.iter().nth(2).expect("a third line");
    let point = Point::Held {
        anchor: third.start().clone(),
        offset: 0,
    };
    let script = reader.script();
    let third = script.span(el("document"), 16, 16);
    script.now(Time(3_100_000));
    script.select(third, Ok(()));
    let select = Op::Select(BatchStep::boxed(Select {
        subject: element(&node),
        start: point.clone(),
        end: point,
        through: None,
    }));
    let outcomes = reader.ask(vec![select]);
    assert_eq!(format!("{outcomes:?}"), "[Done(Select(Time(3100000)))]");
}

/// A terminal's screen is read as the lines it shows, from its first visible
/// range to its last, each with its trailing blanks trimmed, and read again as
/// it changes. NVDA takes the first range alone, since a console answers one
/// (`nvda/source/NVDAObjects/UIA/winConsoleUIA.py`, `_getBoundingRange`).
#[test]
fn a_terminals_screen_is_read_as_the_lines_it_shows() {
    let facts = Some(WindowNow {
        raw: raw_window("CASCADIA_HOSTING_WINDOW_CLASS"),
        process: ServingProcess::Process(Pid::of::<9000>()),
        program: Pid::of::<9000>(),
        ..window_now()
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
    // Two ranges show the first two lines, and then, a line more written, the
    // second and the third.
    let mut shows = |text: &str, shown: [(usize, usize); 2]| {
        let script = reader.script();
        script.document_of(el("screen"), text);
        let shown = shown.map(|(from, to)| script.span(el("screen"), from, to));
        script.visible(el("screen"), Ok(Some(shown.into())));
        let outcomes = reader.ask(vec![visible()]);
        let [StepOutcome::Done(Done::Visible(shown))] = outcomes.as_slice() else {
            panic!("{outcomes:?}");
        };
        (shown.text.clone(), shown.at_text_start)
    };
    let first = "PS> dir   \r\nfruit     \r\n";
    assert_eq!(
        shows(first, [(0, 12), (12, 24)]),
        ("PS> dir\r\nfruit\r\n".to_owned(), true)
    );
    assert_eq!(
        shows(&format!("{first}veg       \r\n"), [(12, 24), (24, 36)]),
        ("fruit\r\nveg\r\n".to_owned(), false)
    );
}

/// A `ReadRange` by UI Automation's calls reads its range's text whole, so
/// that a range past `MAX_RANGE_BYTES` is cut and counted whole, as NVDA's
/// `UIATextInfo.text` reads it whole and says the count from 512
/// (`speech/speech.py` 1328 to 1334).
#[test]
fn a_ui_automation_range_is_read_whole_and_cut() {
    use verbatim_model::MAX_RANGE_BYTES;
    let (mut reader, node) = reads(&"a".repeat(2 * MAX_RANGE_BYTES));
    let range = Op::ReadRange(BatchStep::boxed(ReadRange {
        subject: element(&node),
        start: Point::Start,
        end: Point::End,
        through: None,
        trim: false,
    }));
    let outcomes = reader.ask(vec![range]);
    let [StepOutcome::Done(Done::ReadRange(read))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(
        (read.text.len(), read.truncated, read.characters),
        (MAX_RANGE_BYTES, true, 2_097_152)
    );
}

/// A `ReadRange` through the character at its later end is the same whichever
/// end is named first: a review cursor's copy marks its start and end in
/// either order (`nvda/source/globalCommands.py`, `script_review_copy`).
#[test]
fn a_range_through_its_later_end_is_the_same_from_either_end() {
    let (mut reader, node) = reads(LINES);
    let outcomes = reader.ask(vec![read_text(element(&node), Point::Start)]);
    let [StepOutcome::Done(Done::ReadText(line))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let held = |offset| Point::Held {
        anchor: line.chunks.first().start().clone(),
        offset,
    };
    let range = |start, end| {
        Op::ReadRange(BatchStep::boxed(ReadRange {
            subject: element(&node),
            start: held(start),
            end: held(end),
            through: Some(Through {
                start: held(start + 1),
                end: held(end + 1),
            }),
            trim: false,
        }))
    };
    let outcomes = reader.ask(vec![range(1, 5), range(5, 1), range(4, 4)]);
    let read = outcomes.iter().map(|outcome| match outcome {
        StepOutcome::Done(Done::ReadRange(read)) => read.text.as_str(),
        _ => panic!("{outcome:?}"),
    });
    assert_eq!(read.collect::<Vec<_>>(), ["ne tw", "ne tw", "t"]);
}
