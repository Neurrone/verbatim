//! `step ReadTextWithFormatting` through UI Automation: the lines of
//! mockapp's page, whose elements follow Microsoft Edge's.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{FormatAttribute, FormatSet, TextUnit};
use verbatim_protocol::peer::batch::{
    BatchStep, Done, EndEdge, Inner, Op, Piece, Point, ReadSet, ReadTextWithFormatting,
    ReaderChunk, ReaderFields, ReaderFormattedChunks, StartEdge, StepOutcome, Subject,
};
use verbatim_protocol::peer::walk::StepMove;
use verbatim_protocol::peer::{AppFailure, FormattedTextNodeRef};

use crate::common::{Api, Child, MockApp, Reached, Reader, element, hung, path, window};

/// The page's lines (`fixtures/page.json`).
const LINES: [&str; 8] = [
    "Read the news and \n",
    "\u{fffc}\n",
    " today.\n",
    "• Fruit\n",
    "◦ Apple\n",
    "◦ Pear\n",
    "• Bread\n",
    "End bold link",
];

/// `count` lines of `subject` from its start, with the name of each control
/// and whether text is bold.
pub fn lines(subject: Subject<FormattedTextNodeRef>, count: u16) -> Op {
    lines_with(
        subject,
        count,
        &[PropertyId::AutomationId, PropertyId::WindowClass],
    )
}

/// Every property that UI Automation answers of a control.
pub fn of_uia() -> Vec<PropertyId> {
    let entries = verbatim_model::property::PROPERTIES.iter();
    let of_uia = entries.filter(|entry| entry.apis.uia.is_some());
    of_uia.map(|entry| entry.id).collect()
}

/// The same with `properties` read of each control.
pub fn lines_with(
    subject: Subject<FormattedTextNodeRef>,
    count: u16,
    properties: &[PropertyId],
) -> Op {
    lines_asking(
        subject,
        count,
        properties,
        &[FormatAttribute::FontAttributes],
    )
}

/// The same with `formats` read of each run.
pub fn lines_asking(
    subject: Subject<FormattedTextNodeRef>,
    count: u16,
    properties: &[PropertyId],
    formats: &[FormatAttribute],
) -> Op {
    Op::ReadTextWithFormatting(BatchStep::boxed(ReadTextWithFormatting {
        subject,
        at: Point::Start,
        unit: TextUnit::Line,
        count,
        formats: FormatSet::of(formats),
        controls: ReadSet::of_an_element(properties),
        char_offset: true,
    }))
}

/// A line in words: `<id` where a control starts, `~<id` where it had started,
/// `=id` for a leaf, `>` and `>~` where one ends or goes on, `*` before bold
/// text and `?` before text with no formatting read.
pub fn said(chunk: &ReaderChunk<ReaderFields>) -> Vec<String> {
    let mut at = 0;
    let pieces = chunk.fields().pieces().iter();
    pieces
        .map(|piece| match piece {
            Piece::Start(start) => {
                let id = match &start.control.values.answer(PropertyId::AutomationId) {
                    Some(read) => match &read.value {
                        Ok(Some(PropertyValue::Text(id))) => id.clone(),
                        other => panic!("{other:?}"),
                    },
                    None => panic!("no automation id was read"),
                };
                let earlier = match start.edge {
                    StartEdge::Here => "",
                    StartEdge::Earlier => "~",
                };
                let leaf = match start.inner {
                    Inner::Contents => "<",
                    Inner::LeafText => "=",
                };
                format!("{earlier}{leaf}{id}")
            }
            Piece::End(EndEdge::Here) => ">".to_owned(),
            Piece::End(EndEdge::Later) => ">~".to_owned(),
            Piece::End(EndEdge::Unread) => ">?".to_owned(),
            Piece::StandIn { .. } => panic!("UI Automation answers none"),
            Piece::Run(run) => {
                let end = usize::try_from(run.end).expect("an offset");
                let text = chunk.text().get(at..end).expect("whole characters");
                at = end;
                match &run.format {
                    Err(AppFailure::Code(_) | AppFailure::TimedOut | AppFailure::Unreadable) => {
                        format!("?{text}")
                    }
                    Ok(format) if format.bold == Some(true) => format!("*{text}"),
                    Ok(_) => text.to_owned(),
                }
            }
        })
        .collect()
}

/// Reads `count` lines of `app`'s page, reached before `then` changes it.
fn read(app: &mut MockApp, count: u16, then: Option<&str>) -> ReaderFormattedChunks {
    let mut reader = Reader::new();
    let found = reader.keep(vec![path(window(app), &[StepMove::LastChild], &[])]);
    let page = Subject::from(&element(found.last().expect("the page's outcome")));
    if let Some(command) = then {
        app.apply(command);
    }
    let mut outcomes = reader.keep(vec![lines(page, count)]);
    let outcome = outcomes.pop();
    let Some(StepOutcome::Done(Done::ReadTextWithFormatting(read))) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(read.char_offset, Some(0));
    read
}

/// Each line has its controls, cut where it cuts them, and a stretch of two
/// formats is split; the runs joined are the line. A child cut to a range that
/// lies wholly in a control of its own, as "◦ Pear" is, does not answer that
/// control, in NVDA either, which asks only the top of a line for what encloses
/// it (`NVDAObjects/UIA/__init__.py` 768 and 1009). That was seen of both in
/// Edge for a line that starts inside a link in a group and ends past the
/// group (2026-12-25). Edge's own line "◦ Pear" ends before the line break, so
/// it lies in its item, and there both answer both lists and both items.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn value() {
    let mut app = MockApp::start_page();
    let read = read(&mut app, 9, None).chunks;
    let texts: Vec<_> = read.iter().map(ReaderChunk::text).collect();
    assert_eq!(texts, LINES);
    assert!(read.iter().last().is_some_and(ReaderChunk::last));
    let read: Vec<_> = read.iter().map(said).collect();
    let expected: [&[&str]; 8] = [
        &["<first", "Read ", "<news", "the news", ">", " and \n", ">~"],
        &["~<first", "<picture", "\u{fffc}", ">", "\n", ">~"],
        &[" today.\n"],
        &["<list", "<fruit", "• Fruit\n", ">~", ">~"],
        &[
            "~<list",
            "~<fruit",
            "<inner",
            "<apple",
            "◦ Apple",
            ">",
            "\n",
            ">~",
            ">~",
            ">~",
        ],
        &["~<list", "~<fruit", "◦ Pear", ">", "\n", ">~"],
        &["~<list", "• Bread", ">", "\n"],
        &["<last", "End ", "<bold", "*bold", " link", ">", ">"],
    ];
    assert_eq!(read, expected);
}

/// A link that has gone, which its paragraph still lists, leaves its line whole
/// and plain, and every other line as it was.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn gone() {
    let mut app = MockApp::start_page();
    let read = read(&mut app, 9, Some("disconnect news")).chunks;
    let texts: Vec<_> = read.iter().map(ReaderChunk::text).collect();
    assert_eq!(texts, LINES);
    let read: Vec<_> = read.iter().map(said).collect();
    let first = ["<first", "?Read the news and \n", ">~"];
    assert_eq!(read.first().expect("a line"), &first);
    let last = ["<last", "End ", "<bold", "*bold", " link", ">", ">"];
    assert_eq!(read.last().expect("a line"), &last);
}

/// A worker abandoned while the application holds its call answers once the
/// call returns, and makes no call after it.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn hang() {
    let mut app = MockApp::start(Api::Uia);
    let (held, outcome) = hung(&mut app, Child::Notes, |reached| match reached {
        Reached::Element(node) => lines(Subject::from(&node), 1),
        Reached::Answered(_) | Reached::Object(_) => panic!("{reached:?} is no element"),
    });
    assert_eq!(held, "FragmentRoot");
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
}
