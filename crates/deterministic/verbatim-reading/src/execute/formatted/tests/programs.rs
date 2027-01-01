//! The join of a program's runs into one list, over answers written here in
//! words: what is told of each run is what a real one answers
//! (`crates/verbatim-api-matrix`, `contract::step_read_text_with_formatting`).

use verbatim_model::TextUnit;
use verbatim_protocol::peer::batch::{
    BatchStep, ComparePoints, Done, Op, Point, ReadSet, ReadTextWithFormatting, StepOutcome,
    Subject,
};
use verbatim_protocol::peer::{FormattedTextNodeRef, ReaderNodeRef, Time};
use verbatim_test_log::logged;
use verbatim_windows_calls::api::program::{
    FieldPiece, Fields, FieldsAnswer, FieldsEnd, FieldsFrame, FieldsFrom, FieldsPlace, Of,
    ProgramAnswer, ProgramFailure, Reading, Shape, Shapes, Spot, StepAnswer, StepRead, TextAnswer,
    UnitAnswer,
};
use verbatim_windows_calls::api::uia::TextUnit as RangeUnit;
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::raw::{Raw, RawAnswer};
use verbatim_windows_calls::utf16::Utf16;

use super::super::super::calls_tests::Reader;
use super::super::super::steps_tests::{focus, focuses_document};
use super::super::attributes::ids;
use super::{CACHE, formats, key, said};
use crate::platform::Value;
use crate::programs::table;
use crate::scripted::el;
use crate::values::uia::NATIVE_WINDOW;
use verbatim_windows_calls::api::uia::numbers::attribute::FONT_WEIGHT;

/// What one run answered.
#[derive(Clone, Copy)]
struct Ran {
    /// Its pieces: `<` and an element starts it, `<!` one that has gone, `~`
    /// after one that goes on; `>` ends one; the rest is text, bold after `*`.
    pieces: &'static [&'static str],
    ended: FieldsEnd,
    /// The ranges it was reading when it stopped.
    frames: &'static [&'static str],
}

const fn whole(pieces: &'static [&'static str]) -> Ran {
    Ran {
        pieces,
        ended: FieldsEnd::Whole,
        frames: &[],
    }
}

const fn part(pieces: &'static [&'static str], frames: &'static [&'static str]) -> Ran {
    Ran {
        pieces,
        ended: FieldsEnd::NoRoom,
        frames,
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
        pieces.push(if let Some(name) = piece.strip_prefix('<') {
            let control = name.trim_end_matches('~');
            elements.push((control != "!").then(|| el(control)));
            FieldPiece::Start {
                earlier: false,
                leaf: false,
                empty: false,
                later: control != name,
            }
        } else if *piece == ">" {
            FieldPiece::End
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
        ended: Ok(ran.ended),
        pieces: Ok(pieces),
        read_only: Ok(vec![None; elements.len()]),
        selected: Ok(Vec::new()),
        elements: Ok(elements),
        texts: Ok(texts),
        formats: Ok(runs),
        reached: Ok(Some(el("reached"))),
        frames: Ok((1..)
            .zip(ran.frames)
            .map(|(next, range)| FieldsFrame {
                range: el(range),
                next,
                size: 9,
            })
            .collect()),
    }
}

fn asked(from: FieldsFrom, lent: u32) -> Shape {
    Shape::Fields(Fields {
        from,
        properties: CACHE.to_vec(),
        attributes: ids(formats()),
        lent,
    })
}

/// The program that reads the document's first line.
fn first_line() -> Shapes {
    let mut shapes = Shapes::new();
    let shape = Shape::ReadText {
        at: Spot::Start,
        movement: None,
        reading: Reading::Units(RangeUnit::Line),
        count: 1,
        char_offset: false,
    };
    shapes.push(shape).expect("a step of the text's start");
    let row = table::row::<verbatim_protocol::peer::batch::ReadText>();
    let lent = table::LIMIT - row.worst(1);
    shapes
        .push(asked(FieldsFrom::Start(Spot::Step(0, Of::Chunk)), lent))
        .expect("a chunk read before it");
    shapes
}

/// The step that reads it.
fn reads_first_line(document: Subject<FormattedTextNodeRef>) -> Op {
    Op::ReadTextWithFormatting(BatchStep::boxed(ReadTextWithFormatting {
        subject: document,
        at: Point::Start,
        unit: TextUnit::Line,
        count: 1,
        formats: formats(),
        controls: ReadSet::new(),
        char_offset: false,
    }))
}

/// What the run after `run` is asked, with the controls `open`.
fn going_on(run: Ran, open: &[&str]) -> (FieldsFrom, Vec<ObjectId>) {
    let ranges = std::iter::once("reached").chain(run.frames.iter().copied());
    let frame = |place| FieldsFrame {
        range: Spot::Imported(place),
        next: u32::try_from(place).expect("few"),
        size: 9,
    };
    let from = FieldsFrom::Stopped(FieldsPlace {
        reached: Spot::Imported(0),
        open: open.iter().map(|name| number(name)).collect(),
        frames: (1..=run.frames.len()).map(frame).collect(),
    });
    (from, ranges.map(el).collect())
}

/// The runtime id of a control, none for one that has gone.
fn number(name: &str) -> Vec<i32> {
    let ids = [("a", 2), ("b", 3), ("c", 4)];
    let id = ids.iter().find(|(known, _)| *known == name);
    id.map_or_else(Vec::new, |(_, id)| {
        key(*id).expect("a key").runtime_id().0.clone()
    })
}

/// Reads the line `text`, the first of `runs` in the step's own program and
/// each later one where the one before stopped, a failure told by its code;
/// by `due`, the clock at 60 once the first has run. `by_calls` scripts the
/// calls' read of the line. Answers the pieces in words, how many calls into the
/// application were made and how many units the calls had to read.
fn read(
    text: &str,
    runs: &[Result<Ran, i32>],
    due: Option<Time>,
    by_calls: bool,
) -> (Vec<String>, u32, usize) {
    let (pieces, calls, fallbacks) = read_logged(text, runs, due, by_calls);
    (pieces, calls, fallbacks.len())
}

/// The same, with each line that says the calls had to read.
fn read_logged(
    text: &str,
    runs: &[Result<Ran, i32>],
    due: Option<Time>,
    by_calls: bool,
) -> (Vec<String>, u32, Vec<String>) {
    let mut reader = Reader::running_programs();
    let script = reader.script();
    focuses_document(script, true, &[]);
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
        let met = |piece: &&str| {
            piece
                .strip_prefix('<')
                .map(|control| control.trim_end_matches('~'))
                == Some(name)
        };
        let joined = |run: &&Ran| matches!(run.ended, FieldsEnd::Whole | FieldsEnd::NoRoom);
        let mut runs = runs.iter().flatten().filter(joined);
        if !runs.any(|run| run.pieces.iter().any(met)) {
            continue;
        }
        script.runtime_id(el(name), key(id));
        script.caches(name, NATIVE_WINDOW, &Value::I4(0));
    }
    let mut from: Option<Ran> = None;
    let mut open = Vec::new();
    for run in runs {
        let answer = run.map(answered).map_err(ProgramFailure::Execute);
        let step = |read| StepAnswer { ran: None, read };
        let mut shapes = Shapes::new();
        let mut steps = Vec::new();
        let mut range = Vec::new();
        if let Some(before) = from {
            let (from, ranges) = going_on(before, &open);
            shapes
                .push(asked(from, table::LIMIT - table::ALONE))
                .expect("ranges imported");
            range = ranges;
        } else {
            shapes = first_line();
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
        from = run.ok();
        for piece in run.iter().flat_map(|run| run.pieces) {
            if let Some(name) = piece.strip_prefix('<') {
                open.push(name.trim_end_matches('~'));
            } else if *piece == ">" {
                open.pop();
            }
        }
    }
    // What the calls read when a run fails: the whole line, in no control.
    if by_calls {
        script.enclosing_element(el("line"), CACHE, Ok(Some(el("document"))));
        script.children_in_range(el("line"), Ok(Vec::new()));
        super::weighs(script, "line", 400);
    }
    let _ = reader.worker.platform.take_counts();
    let step = reads_first_line(Subject::from(document));
    let (outcomes, lines) = logged(|| reader.ask_due(vec![step], due));
    let [StepOutcome::Done(Done::ReadTextWithFormatting(read))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert_eq!(read.chunks.first().text(), text);
    let fallback = verbatim_log::LineKind::UiaClassicFallback;
    let fallbacks = lines.iter().filter(|line| line.kind == fallback);
    let fallbacks = fallbacks.map(|line| format!("{line:?}")).collect();
    let calls = reader.worker.platform.take_counts().uia;
    (said(read.chunks.first()), calls, fallbacks)
}

/// A run goes on inside the controls the one before was in, which it is told,
/// one that has gone with no id. Equal formatting on both sides is one run, and
/// those around the unit end with it, as each said when it started.
#[test]
fn runs_are_joined_inside_the_controls_open() {
    let runs = [
        Ok(part(
            &["<a~", "one ", "<!", "<b", "two "],
            &["line", "!", "b"],
        )),
        Ok(whole(&["three", ">", ">", " end"])),
    ];
    let read = read("one two three end", &runs, None, false);
    let pieces = ["<", "one ", "<", "two three", ">", " end", ">Later"];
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
        Ok(part(&["so \u{1f600}? ", "\\ud83d"], &["line"])),
        Ok(whole(&["\\ude00"])),
    ];
    let read = read("so \u{1f600}? \u{1f600}", &runs, None, false);
    let pieces = ["so \u{1f600}? \u{1f600}"];
    assert_eq!(read, (pieces.map(str::to_owned).to_vec(), 2, 0));
}

/// A run that fails, answers what is no list, reads nothing or stops where none
/// can go on leaves the whole line to the calls, once, which the log says with
/// the reason.
#[test]
fn a_failed_run_leaves_the_line_to_the_calls_once() {
    let ended = |ended| Ran {
        ended,
        ..part(&["<a", "one "], &["line", "a"])
    };
    let begun = Ok(part(&["<a", "one "], &["line", "a"]));
    for (runs, why) in [
        (&[begun, Err(-1)][..], "0xffffffff"),
        (&[begun, Ok(part(&[], &["line", "a"]))], "nothing to go on"),
        (&[Ok(part(&["one "], &[]))], "not those of the pieces"),
        (
            &[Ok(part(&["one "], &["line", "a"]))],
            "not those of the pieces",
        ),
        (&[Ok(whole(&["one two", ">"]))], "not those of the pieces"),
        (&[Ok(ended(FieldsEnd::NoRuntimeId))], "gives no runtime id"),
        (&[Ok(ended(FieldsEnd::TooDeep))], "more controls than"),
    ] {
        let (read, _, fallbacks) = read_logged("one two", runs, None, true);
        assert_eq!(read, vec!["one two".to_owned()]);
        assert!(
            matches!(fallbacks.as_slice(), [line] if line.contains(why)),
            "{why}: {fallbacks:?}"
        );
    }
}

/// Past half the time no further run starts: what was read stands, but for its
/// last text, after which a control may end, and the rest is plain.
#[test]
fn no_run_starts_once_half_the_time_is_gone() {
    let runs = [Ok(part(&["<a", "one ", "*two "], &["line", "a"]))];
    let read = read("one two three", &runs, Some(Time(100)), false);
    let pieces = ["<", "one ", ">Unread", "TimedOut two three"];
    assert_eq!(read, (pieces.map(str::to_owned).to_vec(), 1, 0));
}

/// A program that fails past half the time leaves the calls half of what is left,
/// as a step whose whole program failed has.
#[test]
fn a_program_that_fails_late_leaves_the_calls_their_time() {
    let deep = Ran {
        ended: FieldsEnd::TooDeep,
        ..part(&["<a", "one "], &["line", "a"])
    };
    let (read, _, fallbacks) = read("one two", &[Ok(deep)], Some(Time(100)), true);
    assert_eq!((read, fallbacks), (vec!["one two".to_owned()], 1));
}

/// A window whose provider lacks an instruction that the read of controls needs
/// has that read made by calls from then on, with no program sent, and its
/// other steps by programs still.
#[test]
fn an_instruction_missing_for_controls_leaves_the_other_steps_their_programs() {
    let mut reader = Reader::running_programs();
    let script = reader.script();
    focuses_document(script, true, &[]);
    let outcomes = reader.ask(vec![focus()]);
    let [StepOutcome::Done(Done::Read(focused))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let ReaderNodeRef::Uia(document) = &focused.node else {
        panic!("{:?} is not an element", focused.node);
    };
    let read = || reads_first_line(Subject::from(document));
    let compares = Op::ComparePoints(BatchStep::boxed(ComparePoints {
        subject: Subject::from(document),
        point: Point::Start,
        than: Point::End,
    }));
    let script = reader.script();
    script.now(Time(0));
    let unsupported = Err(ProgramFailure::Unsupported(0x22));
    script.ran((el("document"), Vec::new()), &first_line(), &unsupported);
    // The calls find no text, which ends their read.
    script.document(el("document"), Ok(None));
    let (_, lines) = logged(|| reader.ask(vec![read()]));
    let fallback =
        |line: &verbatim_test_log::Line| line.kind == verbatim_log::LineKind::UiaClassicFallback;
    assert!(lines.iter().any(fallback), "{lines:?}");

    let script = reader.script();
    script.now(Time(0));
    script.document(el("document"), Ok(None));
    let mut shapes = Shapes::new();
    let shape = Shape::ComparePoints {
        point: Spot::Start,
        than: Spot::End,
    };
    shapes.push(shape).expect("the text's ends");
    let answer = ProgramAnswer {
        text: Ok(true),
        steps: vec![StepAnswer {
            ran: None,
            read: StepRead::ComparePoints(Ok(-1)),
        }],
    };
    script.ran((el("document"), Vec::new()), &shapes, &Ok(answer));
    let (outcomes, lines) = logged(|| reader.ask(vec![read(), compares]));
    assert!(!lines.iter().any(fallback), "{lines:?}");
    assert!(
        matches!(
            outcomes.as_slice(),
            [
                StepOutcome::Refused(_),
                StepOutcome::Done(Done::ComparePoints(_))
            ]
        ),
        "{outcomes:?}"
    );
}
