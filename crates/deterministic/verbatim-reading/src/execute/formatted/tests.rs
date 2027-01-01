//! The reader's read of a line with a link in it, over a platform whose every
//! call is scripted: what it asks, and what it answers once the time is short
//! or a call fails. The orders of children and the units of real providers are
//! the API matrix's (`uia::step_read_text_with_formatting`).

mod programs;
mod walks;

use verbatim_model::{Format, FormatAttribute, FormatSet, TextUnit};
use verbatim_protocol::peer::batch::{
    BatchStep, Done, EndEdge, Inner, ListedText, MAX_RUNS, Op, Piece, Point, ReadSet,
    ReadTextWithFormatting, ReaderChunk, ReaderFields, StartEdge, StepOutcome, Subject,
};
use verbatim_protocol::peer::{AppFailure, ReaderNodeRef, Time};
use verbatim_windows_calls::api::uia::{Endpoint, TextUnit as RangeUnit, UiaPropertyId};

use super::super::calls_tests::Reader;
use super::super::steps_tests::{element, focus, focuses_document, read_text, reads};
use super::attributes::ids;
use super::formatted;
use super::list::{Ended, List};
use crate::platform::{CallError, Value};
use crate::scripted::{Script, el, most};
use crate::text::{Unit, small};
use crate::values::uia::NATIVE_WINDOW;
use verbatim_model::MAX_CHUNK_BYTES;
use verbatim_model::objects::ElementKey;
use verbatim_windows_calls::api::uia::numbers::attribute::FONT_WEIGHT;

const CACHE: &[UiaPropertyId] = &[NATIVE_WINDOW];
/// The line the tests read.
const LINE: &str = "go link on";
const START: Endpoint = Endpoint::Start;
const END: Endpoint = Endpoint::End;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn key(id: i32) -> Result<ElementKey, CallError> {
    crate::platform::element_key(vec![42, id])
}

fn formats() -> FormatSet {
    FormatSet::of(&[FormatAttribute::FontAttributes])
}

/// The attributes of `range`, the font's weight alone given.
fn weighs(script: &mut Script, range: &'static str, weight: i32) {
    let asked = ids(formats());
    let value = |id| {
        if id == FONT_WEIGHT {
            Value::I4(weight)
        } else {
            Value::Absent
        }
    };
    let values = asked.iter().copied().map(value).collect();
    script.attributes(el(range), &asked, Ok(values));
}

/// Reads the document's first line, `text`, by `due`, `rest` scripting what is
/// asked past its plain text. Answers its pieces in words and how many calls
/// it made into the application.
fn read(due: Option<Time>, rest: impl FnOnce(&mut Script)) -> (Vec<String>, u32) {
    let (mut read, calls) = lines((LINE, LINE), (Point::Start, 1), due, rest);
    assert_eq!(read.len(), 1, "{read:?}");
    (read.remove(0), calls)
}

/// Reads `count` lines of a document from an edge of it, `at`. The first is
/// `line` read plain and `answered` with its controls. Each is in words as
/// [`said`] has it.
fn lines(
    (line, answered): (&str, &str),
    (at, count): (Point, u16),
    due: Option<Time>,
    rest: impl FnOnce(&mut Script),
) -> (Vec<Vec<String>>, u32) {
    let mut reader = Reader::new();
    let script = reader.script();
    focuses_document(script, true, &[]);
    let outcomes = reader.ask(vec![focus()]);
    let [StepOutcome::Done(Done::Read(focused))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let ReaderNodeRef::Uia(document) = &focused.node else {
        panic!("{:?} is not an element", focused.node);
    };
    let subject = Subject::from(document);
    let script = reader.script();
    script.document(el("document"), Ok(Some(el("whole"))));
    let (collapsed, edge, before) = match at {
        Point::Start => (END, START, ""),
        Point::End => (START, END, line),
        Point::Held { .. } | Point::Baseline { .. } | Point::Of(..) => panic!("no edge: {at:?}"),
    };
    script.set_end(el("whole"), collapsed, el("whole"), edge, Ok(el("at")));
    script.expand(el("at"), RangeUnit::Line, Ok(el("line")));
    script.set_end(el("line"), END, el("line"), START, Ok(el("start")));
    script.set_end(el("start"), END, el("at"), START, Ok(el("before")));
    script.text(el("before"), most(MAX_CHUNK_BYTES), Ok(units(before)));
    script.text(el("line"), most(MAX_CHUNK_BYTES + 1), Ok(units(line)));
    script.set_end(el("line"), START, el("line"), END, Ok(el("end")));
    script.runtime_id(el("document"), key(1));
    rest(script);
    let _ = reader.worker.platform.take_counts();
    let asked = Op::ReadTextWithFormatting(BatchStep::boxed(ReadTextWithFormatting {
        subject,
        at,
        unit: TextUnit::Line,
        count,
        formats: formats(),
        controls: ReadSet::new(),
        char_offset: false,
    }));
    let outcomes = reader.ask_due(vec![asked], due);
    let [StepOutcome::Done(Done::ReadTextWithFormatting(read))] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let first = read.chunks.first();
    assert_eq!(first.text(), answered);
    assert_eq!(
        usize::try_from(first.offset()),
        Ok(before.len().min(answered.len()))
    );
    let said = read.chunks.iter().map(said).collect();
    (said, reader.worker.platform.take_counts().uia)
}

/// A chunk in words: `<` where a control starts, `~<` where it had started,
/// `=` for one that is a leaf, `>` where one ends and each run's text, bold
/// after `*`, unsaid after `?`, after its failure when it has one, and all of
/// it after its language and a colon when it has one.
fn said(chunk: &ReaderChunk<ReaderFields>) -> Vec<String> {
    let mut at = 0;
    let said = |piece: &Piece<_>| match piece {
        Piece::Start(start) => {
            let earlier = match start.edge {
                StartEdge::Here => "",
                StartEdge::Earlier => "~",
            };
            let leaf = match start.inner {
                Inner::Contents => "<",
                Inner::LeafText => "=",
            };
            format!("{earlier}{leaf}")
        }
        Piece::End(EndEdge::Here) => ">".to_owned(),
        Piece::End(edge) => format!(">{edge:?}"),
        Piece::StandIn { .. } => panic!("no element gives one"),
        Piece::Run(run) => {
            let end = usize::try_from(run.end).expect("an offset");
            let text = chunk.text().get(at..end).expect("whole characters");
            at = end;
            match &run.format {
                Ok(format) => {
                    let language = format.language.as_deref();
                    let language = language.map_or(String::new(), |name| format!("{name}:"));
                    match format.bold {
                        Some(true) => format!("{language}*{text}"),
                        Some(false) => format!("{language}{text}"),
                        None => format!("{language}?{text}"),
                    }
                }
                Err(why) => format!("{why:?} {text}"),
            }
        }
    };
    chunk.fields().pieces().iter().map(said).collect()
}

/// The line lies in the document's own element.
fn in_document(script: &mut Script) {
    script.enclosing_element(el("line"), CACHE, Ok(Some(el("document"))));
}

/// The link's place, up to the read of the text before it.
fn before_link(script: &mut Script) {
    in_document(script);
    script.children_in_range(el("line"), Ok(vec![el("link")]));
    script.runtime_id(el("link"), key(2));
    script.range_of_child(el("document"), el("link"), Ok(Some(el("in link"))));
    script.compare(el("in link"), END, el("line"), START, Ok(7));
    script.compare(el("in link"), START, el("line"), END, Ok(-7));
    script.compare(el("in link"), END, el("line"), END, Ok(-3));
    script.compare(el("in link"), START, el("line"), START, Ok(3));
    script.compare(el("in link"), START, el("in link"), END, Ok(-4));
    script.refresh(el("link"), CACHE, Ok(el("link")));
    script.set_end(el("line"), END, el("in link"), START, Ok(el("go")));
    weighs(script, "go", 400);
    script.text(el("go"), most(MAX_CHUNK_BYTES + 1), Ok(units("go ")));
}

/// A line with no control in it takes three calls more than its plain read:
/// its children, what encloses it and its attributes.
#[test]
fn a_line_with_no_controls_takes_three_calls_more() {
    let mut plain = reads("go link on");
    let (reader, node) = &mut plain;
    reader.worker.platform.take_counts();
    reader.ask(vec![read_text(element(node), Point::Start)]);
    let plain = reader.worker.platform.take_counts().uia;
    let (read, calls) = read(None, |script| {
        script.children_in_range(el("line"), Ok(Vec::new()));
        in_document(script);
        weighs(script, "line", 400);
    });
    assert_eq!(read, ["go link on"]);
    assert_eq!(calls, plain + 3);
}

/// A child whose range cannot be read is skipped, its text read with the text
/// around it.
#[test]
fn a_child_with_no_range_is_skipped() {
    let (read, _) = read(None, |script| {
        in_document(script);
        script.children_in_range(el("line"), Ok(vec![el("link")]));
        script.runtime_id(el("link"), key(2));
        script.range_of_child(el("document"), el("link"), Ok(None));
        script.compare(el("line"), START, el("line"), END, Ok(-10));
        script.set_end(el("line"), END, el("line"), END, Ok(el("line")));
        weighs(script, "line", 400);
        script.text(
            el("line"),
            most(MAX_CHUNK_BYTES + 1),
            Ok(units("go link on")),
        );
    });
    assert_eq!(read, ["go link on"]);
}

/// The whole line, and the same once half the time is gone before the link is
/// gone into: what was read stays, the rest is the text already read, and no
/// call more is made.
#[test]
fn the_rest_is_plain_once_half_the_time_is_gone() {
    let (whole, _) = read(None, |script| {
        before_link(script);
        script.children_in_range(el("in link"), Ok(vec![el("link")]));
        script.caches("link", NATIVE_WINDOW, &Value::I4(0));
        weighs(script, "in link", 400);
        script.text(el("in link"), most(MAX_CHUNK_BYTES + 1), Ok(units("link")));
        script.compare(el("in link"), END, el("line"), END, Ok(-3));
        script.set_end(el("line"), END, el("line"), END, Ok(el("cut")));
        script.set_end(el("cut"), START, el("in link"), END, Ok(el("on")));
        weighs(script, "on", 400);
        script.text(el("on"), most(MAX_CHUNK_BYTES + 1), Ok(units(" on")));
    });
    assert_eq!(whole, ["go ", "=", "link", ">", " on"]);
    let (short, _) = read(Some(Time(100)), |script| {
        before_link(script);
        // The step's start, then one read for each of the calls above.
        script.now(Time(0)).now_after(14, Time(60));
    });
    assert_eq!(short, ["go ", "TimedOut link on"]);
}

/// A failure of the text itself leaves the line plain, with the failure.
#[test]
fn a_failed_read_of_the_text_leaves_it_plain() {
    let gone = AppFailure::Unreadable;
    let (read, _) = read(None, |script| {
        in_document(script);
        script.children_in_range(el("line"), Ok(Vec::new()));
        script.attributes(el("line"), &ids(formats()), Err(CallError::Failed(gone)));
    });
    assert!(
        matches!(read.as_slice(), [only] if only.ends_with(" go link on")),
        "{read:?}"
    );
}

/// The application deletes the line's end between the plain read, with the
/// caret there, and the read of its controls: the line is what is left, and
/// the caret at its end.
#[test]
fn a_line_that_got_shorter_keeps_its_text() {
    let (read, _) = lines((LINE, "go link"), (Point::End, 1), None, |script| {
        before_link(script);
        script.children_in_range(el("in link"), Ok(vec![el("link")]));
        script.caches("link", NATIVE_WINDOW, &Value::I4(0));
        weighs(script, "in link", 400);
        script.text(el("in link"), most(MAX_CHUNK_BYTES + 1), Ok(units("link")));
        script.compare(el("in link"), END, el("line"), END, Ok(0));
    });
    assert_eq!(read, [["go ", "=", "link", ">"]]);
}

/// A document whose text pattern fails is asked for it once, however many
/// children the line has, and they are skipped.
#[test]
fn a_failed_text_pattern_is_asked_for_once() {
    let calls = |children: &'static [&'static str]| {
        read(None, |script| {
            in_document(script);
            script.children_in_range(el("line"), Ok(children.iter().copied().map(el).collect()));
            for (id, child) in (2..).zip(children) {
                script.runtime_id(el(child), key(id));
            }
            let failed = Err(CallError::Failed(AppFailure::Unreadable));
            script.range_of_child(el("document"), el("link"), failed);
            script.compare(el("line"), START, el("line"), END, Ok(-10));
            script.set_end(el("line"), END, el("line"), END, Ok(el("line")));
            weighs(script, "line", 400);
            script.text(el("line"), most(MAX_CHUNK_BYTES + 1), Ok(units(LINE)));
        })
    };
    let one = calls(&["link"]);
    assert_eq!(one.0, [LINE]);
    assert_eq!(calls(&["link", "other", "third"]), one);
}

/// A line of more runs than an answer holds, with the caret past the cut: the
/// line up to the cut, and the caret at its end. A list that no answer holds,
/// which no read makes, is the line plain.
#[test]
fn a_cut_line_and_a_broken_list_keep_the_text() {
    let line = "b".repeat(MAX_RUNS + 9);
    let unit = Unit {
        offset: small(line.len()),
        ..Unit::read((), (), &units(&line))
    };
    let mut list = List::<()>::new();
    let format = |run| {
        Ok(Format {
            bold: Some(run % 2 == 0),
            ..Format::default()
        })
    };
    for run in 0..MAX_RUNS {
        list.text(&units("b"), format(run)).expect("room");
    }
    list.text(&units("b"), format(MAX_RUNS))
        .expect_err("no room");
    let cut = formatted(list.joined(Ended::Full, &line), &unit);
    assert_eq!(cut.text(), "b".repeat(MAX_RUNS));
    assert_eq!(cut.pieces().len(), MAX_RUNS);
    let broken = ListedText {
        text: "b".to_owned(),
        pieces: vec![Piece::<()>::End(EndEdge::Here)],
        outer_missing: false,
        truncated: false,
    };
    let plain = formatted(broken, &unit);
    assert_eq!(plain.text(), line);
    let [Piece::Run(run)] = plain.pieces() else {
        panic!("{plain:?}");
    };
    assert_eq!(run.format, Err(AppFailure::Unreadable));
}
