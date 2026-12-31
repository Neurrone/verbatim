//! `step ReadTextWithFormatting` as remote programs beside the calls: one
//! answer, whole, over mockapp's pages; the runs that a line of many links
//! takes; and a line that no program can read.

use std::marker::PhantomData;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use verbatim_core::features::TextControl;
use verbatim_log::LineKind;
use verbatim_model::property::{HeaderText, PropertyId, PropertyValue};
use verbatim_model::{FormatAttribute, FormatSet, State, TextUnit};
use verbatim_protocol::peer::FormattedTextNodeRef;
use verbatim_protocol::peer::batch::{
    Done, Op, Piece, Point, ReaderFormattedChunks, StepOutcome, Subject,
};
use verbatim_protocol::peer::step::{ReadTextWithFormatting, Step as _};
use verbatim_protocol::peer::walk::StepMove;
use verbatim_reader_rules::platform::{ReadsBy, Runs};
use verbatim_reader_rules::programs::run_segment;
use verbatim_test_log::{Line, logged};
use verbatim_win32::calls;

use crate::common::{Driver, MockApp, Outcome, Reader, batch, element, path, run_of, window};
use crate::uia::step_read_text_with_formatting::{lines, lines_asking, lines_with, of_uia, said};

/// What one way read: the answer in words that hold no id, whole, how many calls
/// into the application it took, and how long.
#[derive(Debug)]
pub(super) struct Way {
    read: ReaderFormattedChunks,
    pub(super) calls: u32,
    took: Duration,
}

fn whole(read: &ReaderFormattedChunks) -> Vec<String> {
    let mut all = vec![format!("{:?}", read.char_offset)];
    for chunk in read.chunks.iter() {
        let (text, offset) = (chunk.text(), chunk.offset());
        let ends = (chunk.last(), chunk.truncated());
        all.push(format!("{text:?} at {offset}, {ends:?}"));
        all.extend(chunk.fields().pieces().iter().map(|piece| match piece {
            Piece::Start(start) => {
                let values = &start.control.values;
                format!("{values:?} {:?} {:?}", start.edge, start.inner)
            }
            other @ (Piece::Run(_) | Piece::StandIn { .. } | Piece::End(_)) => format!("{other:?}"),
        }));
    }
    all
}

/// What is said of each header that `value` answers, one with no text pattern by its
/// name, value and description.
pub(super) fn headers(value: &PropertyValue) -> Vec<String> {
    let PropertyValue::HeaderTexts(headers) = value else {
        panic!("no headers: {value:?}");
    };
    let said = headers.iter().map(|header| match header {
        HeaderText::Whole(text) => text.clone(),
        HeaderText::Parts {
            name,
            value,
            description,
            ..
        } => {
            let parts = [name, value, description].into_iter().flatten();
            let parts: Vec<_> = parts.filter(|part| !part.is_empty()).cloned().collect();
            parts.join(" ")
        }
    });
    said.collect()
}

/// What [`headers`] gives of the property `id` of each control that is a cell.
fn cells_headers(read: &ReaderFormattedChunks, id: PropertyId) -> Vec<Vec<String>> {
    let pieces = read.chunks.iter().flat_map(|chunk| chunk.fields().pieces());
    let cells = pieces.filter_map(|piece| {
        let Piece::Start(start) = piece else {
            return None;
        };
        let answer = start.control.values.answer(id)?.value.as_ref();
        answer.expect("a read").as_ref().map(headers)
    });
    cells.collect()
}

/// The first `count` lines of `app`'s page by programs and by calls, `then`
/// changing the page once it is reached.
fn both(app: &mut MockApp, count: u16, then: Option<&str>) -> [Way; 2] {
    both_of(app, then, |page| lines(page, count))
}

/// The same of the step that `asked` makes of the page.
pub(super) fn both_of(
    app: &mut MockApp,
    then: Option<&str>,
    asked: impl Fn(Subject<FormattedTextNodeRef>) -> Op,
) -> [Way; 2] {
    both_at(app, &[StepMove::LastChild], then, asked)
}

/// The same of the page that `steps` lead to. Programs read the whole of it: calls
/// that answer in one's place give the same answer, and say so in the log alone.
fn both_at(
    app: &mut MockApp,
    steps: &[StepMove],
    then: Option<&str>,
    asked: impl Fn(Subject<FormattedTextNodeRef>) -> Op,
) -> [Way; 2] {
    let (ways, fell) = read_both(app, steps, then, asked);
    assert_eq!(fell, [], "programs read the whole of it");
    ways
}

/// As [`both_of`], of a page `at_fault` as no program can read it, so that the calls
/// answer in the program's place.
pub(super) fn both_by_calls(
    app: &mut MockApp,
    at_fault: &str,
    asked: impl Fn(Subject<FormattedTextNodeRef>) -> Op,
) -> [Way; 2] {
    let (ways, fell) = read_both(app, &[StepMove::LastChild], Some(at_fault), asked);
    assert!(!fell.is_empty(), "calls answer in a program's place");
    ways
}

/// The same answer by programs and by calls, and the lines of the log that say that
/// calls answered in a program's place.
fn read_both(
    app: &mut MockApp,
    steps: &[StepMove],
    then: Option<&str>,
    asked: impl Fn(Subject<FormattedTextNodeRef>) -> Op,
) -> ([Way; 2], Vec<Line>) {
    let mut reader = Reader::new();
    let found = reader.keep(vec![path(window(app), steps, &[])]);
    let page = || Subject::from(&element(found.last().expect("the page's outcome")));
    if let Some(command) = then {
        app.apply(command);
    }
    let fell = Arc::new(Mutex::new(Vec::new()));
    let programs = || -> Driver {
        let fell = Arc::clone(&fell);
        Box::new(move |platform, segment| {
            platform.run_as(Runs::Outpost(ReadsBy::Programs));
            let (ran, lines) = logged(|| run_segment(platform, segment));
            platform.run_as(Runs::Outpost(ReadsBy::Calls));
            let mut fell = fell.lock().expect("held by no other");
            fell.extend(fallbacks(lines));
            ran
        })
    };
    let by_calls =
        || -> Driver { Box::new(|platform, mut segment| segment.run_calls(platform, 0)) };
    let ways: [&dyn Fn() -> Driver; 2] = [&programs, &by_calls];
    let ways = ways.map(|way| {
        // Once to warm up what a thread keeps, such as a program built.
        let mut last = None;
        for _ in 0..2 {
            last = Some(timed(&reader, asked(page()), way()));
        }
        last.expect("a read")
    });
    let [by_programs, by_calls] = &ways;
    assert_eq!(whole(&by_programs.read), whole(&by_calls.read));
    let fell = std::mem::take(&mut *fell.lock().expect("held by no other"));
    (ways, fell)
}

/// The lines of a log that say that calls answer in a program's place.
fn fallbacks(lines: Vec<Line>) -> Vec<Line> {
    let mut lines = lines;
    lines.retain(|line| line.kind == LineKind::UiaClassicFallback);
    lines
}

/// What Core asks of `count` lines of `page` that are spoken, by NVDA's settings as
/// they come.
fn as_core_asks(page: Subject<FormattedTextNodeRef>, count: u16) -> Op {
    let step = ReadTextWithFormatting::<TextControl> {
        subject: page,
        at: Point::Start,
        unit: TextUnit::Line,
        count,
        formats: FormatSet::BY_DEFAULT,
        char_offset: false,
        set: PhantomData,
    };
    step.op(None)
}

fn timed(reader: &Reader, step: Op, mut way: Driver) -> Way {
    let spent = Arc::new(Mutex::new((0, Duration::ZERO)));
    let seen = Arc::clone(&spent);
    let drive: Driver = Box::new(move |platform, segment| {
        let (before, began) = (calls::peek(), Instant::now());
        let ran = way(platform, segment);
        *seen.lock().expect("held by no other") = (calls::peek().uia - before.uia, began.elapsed());
        ran
    });
    let run = run_of(1, batch(vec![step]));
    let Outcome::Ran(run) = reader.worker.run_uncounted(run, drive) else {
        panic!("the step did not run");
    };
    let outcome = run.finish().pop();
    let Some(StepOutcome::Done(Done::ReadTextWithFormatting(read))) = outcome else {
        panic!("{outcome:?}");
    };
    let (calls, took) = *spent.lock().expect("held by no other");
    Way { read, calls, took }
}

pub(super) fn in_words(way: &Way) -> Vec<Vec<String>> {
    way.read.chunks.iter().map(said).collect()
}

/// The program's steps read as by calls, over every page. What the program is
/// made of has its own tests (`contract/facts/`).
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn contract() {
    each_line_is_one_program();
    faulty_controls_are_read_as_by_calls();
    what_a_control_lacks_is_read_as_by_calls();
    a_texts_document_says_whether_it_is_read_only();
    what_a_control_says_by_others_is_read_as_by_calls();
    a_lines_headers_are_read_by_one_program_more();
    an_annotation_of_a_part_is_found();
    a_link_of_the_format_is_told();
    joins();
    many();
    gone();
}

/// Every line of the page is read alike, each by one program; so is one in
/// 20 controls, one in another, with an empty one before its
/// link, one first and one last, which are dropped, and formatting that changes
/// inside a word where the format unit does not end.
fn each_line_is_one_program() {
    let [programs, _] = both(&mut MockApp::start_page(), 9, None);
    assert_eq!((programs.read.chunks.len().get(), programs.calls), (8, 8));

    let [programs, by_calls] = both(&mut MockApp::start_nested(), 2, None);
    println!(
        "RESULT nested: {} and {} calls",
        programs.calls, by_calls.calls
    );
    let words = in_words(&programs);
    let starts = words[0]
        .iter()
        .filter(|piece| piece.starts_with('<'))
        .count();
    assert_eq!((programs.calls, starts), (2, 23), "{words:?}");
    assert!(words[0].contains(&"*e".to_owned()), "{words:?}");
}

/// Controls that a provider lists or places at fault are read as by calls, which
/// follow NVDA. The first line lists the next line's link before its own, and a
/// range with no child has null for its children, as WPF's has.
fn faulty_controls_are_read_as_by_calls() {
    let [programs, _] = both(&mut MockApp::start_faulty(), 13, None);
    let words = in_words(&programs);
    let expected: [&[&str]; 13] = [
        &["one two\n"],
        &[
            "<three", "three", ">", " four ", "<five", "five", ">", "~<four", "", ">", " ", "<six",
            "six", ">", "\n",
        ],
        &["go ", "<long", "on\n", ">~"],
        &["~<long", "and", ">", " on\n"],
        &["<group", "g1\n", ">~"],
        &["~<group", "g2\n", ">"],
        // A control with no range is left out, and one around the text ends the
        // walk up, which drops the last control found.
        &["no range ", "<ranged", "range", ">", "\n"],
        &["in ", "<deep", "deep", ">", " it\n"],
        &["a ", "=own", "leaf", ">", " b\n"],
        &["c ", "<holder", "d ", "<held", "e", ">", " f", ">", " g\n"],
        &["p ", "<broken", "q ", "<gone", "r", ">", " s", ">", " t\n"],
        &["<u", "u", ">", " ", "<v", "v", ">", " w x\n"],
        &["plain"],
    ];
    assert_eq!(words, expected);

    // The link has gone, so what its group holds cannot be asked.
    let [programs, _] = both(&mut MockApp::start_faulty(), 13, Some("disconnect gone"));
    let last = &in_words(&programs)[10];
    assert_eq!(last, &["p ", "<broken", "?q r s", ">", " t\n"]);
    // One directly in the page leaves the whole of its lines plain.
    let [programs, _] = both(&mut MockApp::start_faulty(), 13, Some("disconnect ranged"));
    assert_eq!(in_words(&programs)[6], ["?no range range\n"]);
}

/// Every property that UI Automation answers of a control, of controls that
/// lack most of them: what a program's cache holds in place of one is never
/// taken for the application's answer. No call follows the program, though the last
/// has a text of its own, but for the two properties that Core asks of a focus
/// alone, never of a control in a text: the last's text pattern and whether its
/// text can be selected are then a call each, made once for both.
fn what_a_control_lacks_is_read_as_by_calls() {
    let every = of_uia();
    let of_a_focus = [PropertyId::TextCanBeSelected, PropertyId::WindowLineCount];
    let mut of_a_control = every.clone();
    of_a_control.retain(|id| !of_a_focus.contains(id));
    assert_eq!(of_a_control.len() + of_a_focus.len(), every.len());
    for (properties, calls) in [(of_a_control, 1), (every, 3)] {
        let [programs, _] = both_of(&mut MockApp::start_lacking(), None, |page| {
            lines_with(page, 1, &properties)
        });
        assert_eq!(programs.calls, calls);
    }
}

/// A control with a text and no value is read-only as its document says, which
/// the program asks: no call follows it.
fn a_texts_document_says_whether_it_is_read_only() {
    let [programs, _] = both_of(&mut MockApp::start_lacking(), None, |page| {
        lines_with(page, 1, &[PropertyId::States])
    });
    assert_eq!(programs.calls, 1);
    let chunk = programs.read.chunks.first();
    let states = chunk.fields().pieces().iter().filter_map(|piece| {
        let read = piece.control()?.values.answer(PropertyId::States)?;
        Some(
            matches!(&read.value, Ok(Some(PropertyValue::States(states)))
            if states.contains(State::ReadOnly)),
        )
    });
    assert_eq!(
        states.collect::<Vec<_>>(),
        [false, false, false, false, true]
    );
}

/// The item selected in a combo box with no value is read by the line's program,
/// and the headers of its cells by one more: no call follows them.
fn what_a_control_says_by_others_is_read_as_by_calls() {
    let asked = [
        PropertyId::RowHeaderText,
        PropertyId::ColumnHeaderText,
        PropertyId::Value,
    ];
    let of = |count| {
        both_of(&mut MockApp::start_cells(), None, |page| {
            lines_with(page, count, &asked)
        })
    };
    let [programs, by_calls] = of(1);
    println!("RESULT cells: {programs:?} and {by_calls:?}");
    let read = whole(&programs.read).concat();
    assert!(read.contains("\"Dark\""), "{read}");
    let told = |id| cells_headers(&programs.read, id);
    assert_eq!(told(PropertyId::RowHeaderText), [["Files"]]);
    let columns = [["Size 40", "on disk", "Files"]];
    assert_eq!(told(PropertyId::ColumnHeaderText), columns);
    assert_eq!(programs.calls, 2);
    let [programs, _] = of(2);
    assert_eq!(programs.calls, 4);
}

/// The headers of a line's cells are read by one program after the line's, each
/// once: a line without cells makes no second one, and more than one takes make a
/// third.
fn a_lines_headers_are_read_by_one_program_more() {
    let asked = [PropertyId::RowHeaderText, PropertyId::ColumnHeaderText];
    let line = |page| lines_with(page, 1, &asked);
    let names: Vec<_> = (0..40)
        .map(|n| format!("{} {n}", if n % 2 == 0 { "Name" } else { "Text" }))
        .collect();
    let mut app = MockApp::start_headers();
    for (place, columns, programs) in [
        (0, &[][..], 1),
        (1, &names[..1], 2),
        (2, &names[1..7], 2),
        (3, &names[..3], 2),
        (4, &names[..], 3),
        (5, &names[..2], 2),
    ] {
        let mut steps = vec![StepMove::LastChild];
        steps.resize(place + 1, StepMove::Previous);
        let ways = both_at(&mut app, &steps, None, line);
        println!(
            "RESULT headers {place}: {:?}",
            ways.each_ref().map(|way| (way.calls, way.took))
        );
        let read = cells_headers(&ways[0].read, PropertyId::ColumnHeaderText);
        let cells = if place == 3 {
            10
        } else {
            usize::from(!columns.is_empty())
        };
        assert_eq!(read, vec![columns; cells], "page {place}");
        assert_eq!(ways[0].calls, programs, "page {place}");
    }
}

/// A line that answers one word's misspelling for the whole of it is split, by
/// programs as by calls, and only the word is misspelled; a line with none is
/// one run.
fn an_annotation_of_a_part_is_found() {
    let spelling = [FormatAttribute::SpellingErrors];
    let [programs, _] = both_of(&mut MockApp::start_annotated(), None, |page| {
        lines_asking(page, 2, &[PropertyId::AutomationId], &spelling)
    });
    let chunks = programs.read.chunks.iter();
    let runs = chunks.map(|chunk| {
        let pieces = chunk.fields().pieces();
        let runs = pieces.iter().filter_map(|piece| {
            let Piece::Run(run) = piece else {
                return None;
            };
            let format = run.format.as_ref().expect("a format");
            Some((run.end, format.spelling_error == Some(true)))
        });
        runs.collect::<Vec<_>>()
    });
    let expected = [
        vec![
            (4, false),
            (10, true),
            (15, false),
            (19, false),
            (20, false),
        ],
        vec![(5, false)],
    ];
    assert_eq!(runs.collect::<Vec<_>>(), expected);
}

/// What Core asks of a text tells which part is a link of its format, by programs as
/// by calls: the word that is one, and none of a text whose provider does not
/// support the attribute.
fn a_link_of_the_format_is_told() {
    let links = |app: &mut MockApp| {
        let [programs, _] = both_of(app, None, |page| as_core_asks(page, 2));
        let chunks = programs.read.chunks.iter();
        let pieces = chunks.flat_map(|chunk| chunk.fields().pieces());
        let runs = pieces.filter_map(|piece| {
            let Piece::Run(run) = piece else {
                return None;
            };
            Some(run.format.as_ref().expect("a format").link)
        });
        runs.collect::<Vec<_>>()
    };
    let told = links(&mut MockApp::start_annotated());
    assert_eq!(told, [None, None, None, Some(true), None, None]);
    let told = links(&mut MockApp::start_page());
    assert!(told.iter().all(Option::is_none), "{told:?}");
}

/// The lines of `app`'s page by calls, and by programs lent at most the least
/// from `least` on that reads each of them by programs, then four more such
/// budgets, `apart` from one to the next: the same answer. Under a budget too
/// small to begin a line the calls read it, which says nothing of a join. The
/// most programs one read took.
fn joined(app: &MockApp, count: u16, least: u32, apart: usize) -> u32 {
    let mut reader = Reader::new();
    let found = reader.keep(vec![path(window(app), &[StepMove::LastChild], &[])]);
    let page = || {
        let page = Subject::from(&element(found.last().expect("the page's outcome")));
        lines(page, count + 1)
    };
    let by_calls: Driver = Box::new(|platform, mut segment| segment.run_calls(platform, 0));
    let expected = whole(&timed(&reader, page(), by_calls).read);
    let (mut most, mut alone) = (0, 0);
    for budget in (least..10_000).step_by(apart) {
        let fell = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&fell);
        let within: Driver = Box::new(move |platform, segment| {
            platform.lend_at_most(budget);
            let (ran, lines) = logged(|| run_segment(platform, segment));
            *seen.lock().expect("held by no other") = fallbacks(lines);
            ran
        });
        let way = timed(&reader, page(), within);
        let fell = fell.lock().expect("held by no other");
        assert_eq!(whole(&way.read), expected, "lent {budget}");
        for line in fell.iter() {
            let line = format!("{line:?}");
            let small = ["nothing to go on", "more controls than a run has room for"];
            let small = small.iter().any(|why| line.contains(why));
            assert!(small, "lent {budget}: {line}");
        }
        if fell.is_empty() {
            println!("RESULT {count} lines lent {budget}: {} programs", way.calls);
            most = most.max(way.calls);
            alone += 1;
            if alone == 5 {
                break;
            }
        }
    }
    assert_eq!(alone, 5, "too few budgets read every line");
    most
}

/// Lines read by several runs each are what the calls read, with nothing lost or
/// read otherwise where two join, on every page: under
/// a few budgets, at each of which the runs stop elsewhere. That every place a run can stop at joins is the
/// program's own case (`contract/facts/fields.rs`).
fn joins() {
    let most = joined(&MockApp::start_joins(), 6, 700, 60);
    assert!(most > 12, "{most}");
    let most = joined(&MockApp::start_page(), 8, 450, 40);
    assert!(most > 12, "{most}");
    let most = joined(&MockApp::start_nested(), 2, 1_400, 90);
    assert!(most > 3, "{most}");
    let most = joined(&MockApp::start_links(), 4, 600, 900);
    assert!(most > 100, "{most}");
}

/// A line of 30 links is one program and one of 130 is three, joined where one
/// stopped; 60 in a group are two, joined inside it; with the answer of the calls.
/// Asked all that Core asks of a line it speaks, the longer ones take one more.
fn many() {
    let mut app = MockApp::start_links();
    let mut runs = |asked: fn(_, u16) -> Op| {
        [1, 2, 3, 4].map(|lines| {
            let [programs, by_calls] = both_of(&mut app, None, |page| asked(page, lines));
            println!(
                "RESULT {lines} lines: {} runs in {:?}, {} calls in {:?}",
                programs.calls, programs.took, by_calls.calls, by_calls.took
            );
            programs.calls
        })
    };
    assert_eq!(runs(lines), [1, 2, 5, 7]);
    assert_eq!(runs(as_core_asks), [1, 2, 6, 8]);
}

/// A link that has gone, which its paragraph still lists, is read as by calls.
fn gone() {
    let [programs, _] = both(&mut MockApp::start_page(), 9, Some("disconnect news"));
    let first = &in_words(&programs)[0];
    assert_eq!(first, &["<first", "?Read the news and \n", ">~"]);

    // One gone deep in others leaves their text plain, inside them.
    let [programs, _] = both(&mut MockApp::start_nested(), 2, Some("disconnect word"));
    let first = &in_words(&programs)[0];
    let starts = first.iter().filter(|piece| piece.starts_with('<')).count();
    assert_eq!((starts, first.len()), (20, 41), "{first:?}");
}
