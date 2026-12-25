//! The reader's read of a line with a link in it, over a platform whose every
//! call is scripted: what it asks, and what it answers once the time is short
//! or a call fails. The orders of children and the units of real providers are
//! the API matrix's (`uia::step_read_text_with_formatting`).

mod walks;

use verbatim_model::{FormatAttribute, FormatSet, TextUnit};
use verbatim_protocol::peer::batch::{
    BatchStep, Done, EndEdge, Inner, Op, Piece, Point, ReadSet, ReadTextWithFormatting,
    ReaderChunk, ReaderFields, StartEdge, StepOutcome, Subject,
};
use verbatim_protocol::peer::{AppFailure, ReaderNodeRef, Time};
use verbatim_windows_calls::api::uia::{Endpoint, TextUnit as RangeUnit, UiaPropertyId};

use super::super::calls_tests::Reader;
use super::super::steps_tests::{OWN, focus, focuses_document};
use super::attributes::{FONT_WEIGHT, ids};
use crate::platform::{CallError, Value};
use crate::scripted::{Script, el, most};
use crate::values::uia::{AUTOMATION_ID, CONTROL_TYPE, NATIVE_WINDOW};
use verbatim_model::MAX_CHUNK_BYTES;
use verbatim_model::objects::ElementKey;

const CACHE: &[UiaPropertyId] = &[CONTROL_TYPE, AUTOMATION_ID, NATIVE_WINDOW];
/// The line every test but Word's reads.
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
    let (mut read, calls) = lines((LINE, LINE), 1, due, rest);
    assert_eq!(read.len(), 1, "{read:?}");
    (read.remove(0), calls)
}

/// Reads `count` lines of a document whose first is `line` read plain and
/// `answered` with its controls, each in words as [`said`] has it.
fn lines(
    (line, answered): (&str, &str),
    count: u16,
    due: Option<Time>,
    rest: impl FnOnce(&mut Script),
) -> (Vec<Vec<String>>, u32) {
    let mut reader = Reader::new();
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
    let subject = Subject::from(document);
    let script = reader.script();
    script.document(el("document"), Ok(Some(el("whole"))));
    script.set_end(el("whole"), END, el("whole"), START, Ok(el("top")));
    script.expand(el("top"), RangeUnit::Line, Ok(el("line")));
    script.set_end(el("line"), END, el("line"), START, Ok(el("start")));
    script.set_end(el("start"), END, el("top"), START, Ok(el("before")));
    script.text(el("before"), most(MAX_CHUNK_BYTES), Ok(Vec::new()));
    script.text(el("line"), most(MAX_CHUNK_BYTES + 1), Ok(units(line)));
    script.set_end(el("line"), START, el("line"), END, Ok(el("end")));
    script.runtime_id(el("document"), key(1));
    rest(script);
    let _ = reader.worker.platform.take_counts();
    let asked = Op::ReadTextWithFormatting(BatchStep::boxed(ReadTextWithFormatting {
        subject,
        at: Point::Start,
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
    assert_eq!(read.chunks.first().text(), answered);
    let said = read.chunks.iter().map(said).collect();
    (said, reader.worker.platform.take_counts().uia)
}

/// A chunk in words: `<` where a control starts, `~<` where it had started,
/// `=` for one that is a leaf, `>` where one ends and each run's text, bold
/// after `*`, unsaid after `?`, after its failure when it has one.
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
                Ok(format) => match format.bold {
                    Some(true) => format!("*{text}"),
                    Some(false) => text.to_owned(),
                    None => format!("?{text}"),
                },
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
    // The text pattern and its document, five changes of a range of two calls
    // each, and two reads of text.
    let plain = 14;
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
        script.caches("link", CONTROL_TYPE, &Value::I4(50005));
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
