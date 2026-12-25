//! `step ReadTextWithFormatting` as remote programs beside the calls: one
//! answer, whole, over mockapp's pages; the runs that a line of many links
//! takes; and a line that no program can read.

use super::{element_properties, fields};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use verbatim_protocol::peer::batch::{
    Done, Op, Piece, ReaderFormattedChunks, StepOutcome, Subject,
};
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::walk::StepMove;
use verbatim_reader_rules_rewrite::programs::run_segment;
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_win32::calls;

use crate::common::{Driver, MockApp, Outcome, Reader, batch, element, path, window};
use crate::uia::step_read_text_with_formatting::{lines, said};

/// What one way read: the answer in words that hold no id, whole, how many calls
/// into the application it took, and how long.
#[derive(Debug)]
struct Way {
    read: ReaderFormattedChunks,
    calls: u32,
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

/// The first `count` lines of `app`'s page by programs and by calls, `then`
/// changing the page once it is reached.
fn both(app: &mut MockApp, count: u16, then: Option<&str>) -> [Way; 2] {
    let mut reader = Reader::new();
    let found = reader.keep(vec![path(window(app), &[StepMove::LastChild], &[])]);
    let page = || Subject::from(&element(found.last().expect("the page's outcome")));
    if let Some(command) = then {
        app.apply(command);
    }
    let programs: fn() -> Driver = || Box::new(run_segment);
    let by_calls: fn() -> Driver =
        || Box::new(|platform, mut segment| segment.run_calls(platform, 0));
    let ways = [programs, by_calls].map(|way| {
        // Once to warm up what a thread keeps, such as a program built.
        let mut last = None;
        for _ in 0..2 {
            last = Some(timed(&reader, lines(page(), count), way()));
        }
        last.expect("a read")
    });
    let [programs, by_calls] = &ways;
    assert_eq!(whole(&programs.read), whole(&by_calls.read));
    ways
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
    let run = Run::new(request(1), None, batch(vec![step]), TRACE);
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

fn in_words(way: &Way) -> Vec<Vec<String>> {
    way.read.chunks.iter().map(said).collect()
}

/// Everything pinned of the program: the steps read as by calls here, then the
/// program run alone and what its answer holds.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn contract() {
    each_line_is_one_program();
    many();
    gone();
    fields::each_line_is_read_as_by_calls();
    fields::a_run_with_no_more_room_leaves_the_rest_from_a_clean_place();
    fields::a_line_of_many_links_is_read_in_few_runs();
    element_properties::a_cells_grid_and_headers_are_kept_in_a_runs_answer();
    element_properties::a_child_gone_in_a_run_fails_what_reads_it_alone();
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

/// A line of 30 links is one program and one of 130 is four, joined where one
/// stopped; 60 in a group are two, joined inside it; with the answer of the calls.
fn many() {
    let mut app = MockApp::start_links();
    let runs = [1, 2, 3, 4].map(|lines| {
        let [programs, by_calls] = both(&mut app, lines, None);
        println!(
            "RESULT {lines} lines: {} runs in {:?}, {} calls in {:?}",
            programs.calls, programs.took, by_calls.calls, by_calls.took
        );
        programs.calls
    });
    assert_eq!(runs, [1, 2, 6, 8]);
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
