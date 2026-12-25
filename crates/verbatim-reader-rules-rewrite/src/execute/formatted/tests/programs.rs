//! The join of a program's runs into one list, over answers written here in
//! words: what is told of each run is what a real one answers
//! (`crates/verbatim-api-matrix`, `contract::step_read_text_with_formatting`).

use verbatim_model::TextUnit;
use verbatim_protocol::peer::batch::{
    BatchStep, Done, Op, Point, ReadSet, ReadTextWithFormatting, StepOutcome, Subject,
};
use verbatim_protocol::peer::{ReaderNodeRef, Time};
use verbatim_test_log::logged;
use verbatim_windows_calls::api::program::{
    FieldPiece, Fields, FieldsAnswer, Of, ProgramAnswer, ProgramFailure, Reading, Shape, Shapes,
    Spot, StepAnswer, StepRead, TextAnswer, UnitAnswer,
};
use verbatim_windows_calls::api::uia::TextUnit as RangeUnit;
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::raw::{Raw, RawAnswer};
use verbatim_windows_calls::utf16::Utf16;

use super::super::super::calls_tests::Reader;
use super::super::super::steps_tests::{OWN, focus, focuses_document};
use super::super::attributes::{FONT_WEIGHT, ids};
use super::{CACHE, formats, key, said};
use crate::platform::Value;
use crate::programs::table;
use crate::scripted::el;
use crate::values::uia::NATIVE_WINDOW;

/// What one run answered.
#[derive(Clone, Copy)]
struct Ran {
    /// Its pieces: `<` and an element starts it, `~<` one that had started
    /// before, `<!` one that has gone; `>` ends one, `>~` one that goes on;
    /// the rest is text, bold after `*`.
    pieces: &'static [&'static str],
    /// What another run goes on from: how many pieces come before it, and the
    /// range left. None when it read all.
    left: Option<(u32, &'static str)>,
}

const fn whole(pieces: &'static [&'static str]) -> Ran {
    Ran { pieces, left: None }
}

const fn part(pieces: &'static [&'static str], left: (u32, &'static str)) -> Ran {
    Ran {
        pieces,
        left: Some(left),
    }
}

/// The attributes of a run of `weight`.
fn weighed(weight: i64) -> Vec<Raw> {
    let raw = |(vt, v)| Raw::Variant(Box::new(RawAnswer { vt, v }));
    let value = |id| {
        raw(if id == FONT_WEIGHT {
            (3, Raw::Int(weight))
        } else {
            (13, Raw::NotSupported)
        })
    };
    ids(formats()).into_iter().map(value).collect()
}

fn answered(ran: Ran) -> FieldsAnswer<ObjectId> {
    let (mut pieces, mut elements) = (Vec::new(), Vec::new());
    let (mut texts, mut runs) = (Vec::new(), Vec::new());
    for piece in ran.pieces {
        let start = piece.strip_prefix('~').unwrap_or(piece);
        pieces.push(if let Some(name) = start.strip_prefix('<') {
            elements.push((name != "!").then(|| el(name)));
            FieldPiece::Start {
                earlier: start != *piece,
                leaf: false,
                empty: false,
            }
        } else if let Some(end) = piece.strip_prefix('>') {
            FieldPiece::End { later: end == "~" }
        } else {
            let text = piece.strip_prefix('*');
            runs.push(Ok(weighed(if text.is_some() { 700 } else { 400 })));
            // Half of a character is written by its number.
            let text = text.unwrap_or(piece);
            texts.push(Some(match text {
                "\\ud83d" => Utf16::new(vec![0xd83d]),
                "\\ude00" => Utf16::new(vec![0xde00]),
                text => Utf16::from(text),
            }));
            FieldPiece::Run
        });
    }
    FieldsAnswer {
        whole: Ok(ran.left.is_none()),
        pieces: Ok(pieces),
        elements: Ok(elements),
        texts: Ok(texts),
        formats: Ok(runs),
        clean: Ok(ran.left.map_or(0, |(clean, _)| clean)),
        rest: Ok(ran.left.map(|(_, rest)| el(rest))),
    }
}

fn asked(range: Spot, lent: u32) -> Shape {
    Shape::Fields(Fields {
        range,
        properties: CACHE.to_vec(),
        attributes: ids(formats()),
        lent,
    })
}

/// Reads the line `text`, the first of `runs` in the step's own program and
/// each later one of what the one before left, a failure told by its code;
/// by `due`, the clock at 60 once the first has run. `by_calls` scripts the
/// calls' read of the line. Answers the pieces in words, how many calls into the
/// application were made and how many units the calls had to read.
fn read(
    text: &str,
    runs: &[Result<Ran, i32>],
    due: Option<Time>,
    by_calls: bool,
) -> (Vec<String>, u32, usize) {
    let mut reader = Reader::running_programs();
    let script = reader.script();
    focuses_document(script, true, &[]);
    script.refresh(el("document"), OWN, Ok(el("document")));
    let outcomes = reader.ask(vec![focus()]);
    let [StepOutcome::Done(Done::Read(focused))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let ReaderNodeRef::Uia(document) = &focused.node else {
        panic!("{:?} is not an element", focused.node);
    };
    let script = reader.script();
    script.now(Time(0));
    if due.is_some() {
        script.now_after(1, Time(60));
    }
    script.runtime_id(el("document"), key(1));
    for (name, id) in [("a", 2), ("b", 3), ("c", 4)] {
        let met = |piece: &&str| piece.trim_start_matches(['~', '<']) == name;
        let joined = |run: &&Ran| !matches!(run.left, Some((0, _)));
        let mut runs = runs.iter().flatten().filter(joined);
        if !runs.any(|run| run.pieces.iter().any(met)) {
            continue;
        }
        script.runtime_id(el(name), key(id));
        script.caches(name, NATIVE_WINDOW, &Value::I4(0));
    }
    let mut from = None;
    for run in runs {
        let answer = run.map(answered).map_err(ProgramFailure::Execute);
        let step = |read| StepAnswer { ran: None, read };
        let mut shapes = Shapes::new();
        let mut steps = Vec::new();
        let mut range = Vec::new();
        if let Some(rest) = from {
            shapes
                .push(asked(Spot::Imported(0), table::LIMIT - table::ALONE))
                .expect("a range imported");
            range.push(el(rest));
        } else {
            let shape = Shape::ReadText {
                at: Spot::Start,
                movement: None,
                reading: Reading::Units(RangeUnit::Line),
                count: 1,
                char_offset: false,
            };
            shapes.push(shape).expect("a step of the text's start");
            let row = table::row(verbatim_protocol::peer::batch::OpKind::ReadText);
            let lent = table::LIMIT - row.expect("its row").worst(1);
            shapes
                .push(asked(Spot::Step(0, Of::Chunk), lent))
                .expect("a chunk read before it");
            steps.push(step(StepRead::ReadText(TextAnswer {
                moved: Ok(0),
                first: UnitAnswer {
                    start: Ok(Some(el("start"))),
                    range: Ok(Some(el("line"))),
                    text: Ok(Some(Utf16::from(text))),
                    before: Some(Ok(None)),
                },
                rest: Vec::new(),
                found: Vec::new(),
                ended: Vec::new(),
                span: None,
                end: Ok(Some(el("end"))),
                before: None,
            })));
        }
        let answer = answer.map(|fields| {
            steps.push(step(StepRead::Fields(fields)));
            ProgramAnswer {
                text: Ok(true),
                steps,
            }
        });
        script.ran((el("document"), range), &shapes, &answer);
        from = run.ok().and_then(|run| run.left).map(|(_, rest)| rest);
    }
    // What the calls read when a run fails: the whole line, in no control.
    if by_calls {
        script.enclosing_element(el("line"), CACHE, Ok(Some(el("document"))));
        script.children_in_range(el("line"), Ok(Vec::new()));
        super::weighs(script, "line", 400);
    }
    let _ = reader.worker.platform.take_counts();
    let step = Op::ReadTextWithFormatting(BatchStep::boxed(ReadTextWithFormatting {
        subject: Subject::from(document),
        at: Point::Start,
        unit: TextUnit::Line,
        count: 1,
        formats: formats(),
        controls: ReadSet::new(),
        char_offset: false,
    }));
    let (outcomes, lines) = logged(|| reader.ask_due(vec![step], due));
    let [StepOutcome::Done(Done::ReadTextWithFormatting(read))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(read.chunks.first().text(), text);
    let fallback = verbatim_log::LineKind::UiaClassicFallback;
    let fallbacks = lines.iter().filter(|line| line.kind == fallback).count();
    let calls = reader.worker.platform.take_counts().uia;
    (said(read.chunks.first()), calls, fallbacks)
}

/// A run goes on inside the controls the one before was in, whose starts are
/// not said again, and equal formatting on both sides is one run.
#[test]
fn runs_are_joined_inside_the_controls_open() {
    let runs = [
        Ok(part(&["<a", "one ", "<b", "two "], (4, "rest"))),
        Ok(whole(&["~<a", "~<b", "three", ">", " end", ">"])),
    ];
    let read = read("one two three end", &runs, None, false);
    let pieces = ["<", "one ", "<", "two three", ">", " end", ">"];
    assert_eq!(read, (pieces.map(str::to_owned).to_vec(), 2, 0));
}

/// What a run read past the last place it can be left at is read again by the
/// next, so it is not said twice.
#[test]
fn what_is_past_the_place_left_is_read_again() {
    let runs = [
        Ok(part(&["one ", "<a", "li"], (1, "rest"))),
        Ok(whole(&["<a", "link", ">"])),
    ];
    let read = read("one link", &runs, None, false);
    let pieces = ["one ", "<", "link", ">"];
    assert_eq!(read, (pieces.map(str::to_owned).to_vec(), 2, 0));
}

/// A control the next run does not meet again ends where the last stopped,
/// with those in it, and one it meets instead starts there, begun earlier.
#[test]
fn a_control_that_vanished_ends_and_one_that_appeared_starts() {
    let runs = [
        Ok(part(&["<a", "<b", "one "], (3, "rest"))),
        Ok(whole(&["~<a", "~<c", "two", ">", ">"])),
    ];
    let read = read("one two", &runs, None, false);
    let pieces = ["<", "<", "one ", ">Later", "~<", "two", ">", ">"];
    assert_eq!(read, (pieces.map(str::to_owned).to_vec(), 2, 0));
}

/// A control that has gone since it was met is left out, and its text is read.
#[test]
fn a_control_that_has_gone_leaves_its_text() {
    let runs = [Ok(whole(&["one ", "<!", "<a", "two", ">", ">", " on"]))];
    let read = read("one two on", &runs, None, false);
    let pieces = ["one ", "<", "two", ">", " on"];
    assert_eq!(read, (pieces.map(str::to_owned).to_vec(), 1, 0));
}

/// A character whose halves two runs of text answered is whole.
#[test]
fn a_character_split_between_two_runs_is_whole() {
    let runs = [
        Ok(part(&["so \u{1f600}? ", "\\ud83d"], (2, "rest"))),
        Ok(whole(&["\\ude00"])),
    ];
    let read = read("so \u{1f600}? \u{1f600}", &runs, None, false);
    let pieces = ["so \u{1f600}? \u{1f600}"];
    assert_eq!(read, (pieces.map(str::to_owned).to_vec(), 2, 0));
}

/// A run that fails, answers what is no list, or leaves nowhere to go on from
/// leaves the whole line to the calls, once, which the log says.
#[test]
fn a_failed_run_leaves_the_line_to_the_calls_once() {
    let begun = Ok(part(&["<a", "one "], (2, "rest")));
    for runs in [
        &[begun, Err(-1)][..],
        &[Ok(part(&["<a", "one "], (0, "rest")))],
        &[Ok(whole(&["<a", "one two"]))],
        &[Ok(whole(&["one two", ">"]))],
    ] {
        let (read, _, fallbacks) = read("one two", runs, None, true);
        assert_eq!((read, fallbacks), (vec!["one two".to_owned()], 1));
    }
}

/// Past half the time no further run starts: what was read stands, and the
/// rest is plain.
#[test]
fn no_run_starts_once_half_the_time_is_gone() {
    let runs = [Ok(part(&["<a", "one ", "*two "], (3, "rest")))];
    let read = read("one two three", &runs, Some(Time(100)), false);
    let pieces = ["<", "one ", "*two ", ">Unread", "TimedOut three"];
    assert_eq!(read, (pieces.map(str::to_owned).to_vec(), 1, 0));
}
