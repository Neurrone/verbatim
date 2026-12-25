//! `step ReadTextWithFormatting` as remote programs beside the calls: one
//! answer, whole, over mockapp's pages; the runs that a line of many links
//! takes; and a line that no program can read.

use std::collections::BTreeMap;
use std::iter::StepBy;
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use verbatim_log::LineKind;
use verbatim_protocol::peer::FormattedTextNodeRef;
use verbatim_protocol::peer::batch::{
    Done, Op, Piece, ReaderFormattedChunks, StepOutcome, Subject,
};
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::walk::StepMove;
use verbatim_reader_rules_rewrite::programs::run_segment;
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_test_log::logged;
use verbatim_win32::calls;

use crate::common::{Driver, MockApp, Outcome, Reader, batch, element, path, window};
use crate::uia::step_read_text_with_formatting::{lines, lines_with, of_uia, said};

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
    both_of(app, then, |page| lines(page, count))
}

/// The same of the step that `asked` makes of the page.
fn both_of(
    app: &mut MockApp,
    then: Option<&str>,
    asked: impl Fn(Subject<FormattedTextNodeRef>) -> Op,
) -> [Way; 2] {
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
            last = Some(timed(&reader, asked(page()), way()));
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

/// Every line of the page is read alike, each by one program; so is one in
/// 20 controls, one in another, with an empty one before its
/// link, one first and one last, which are dropped, and formatting that changes
/// inside a word where the format unit does not end.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn contract() {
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

/// Every property that UI Automation answers of a control, of controls that
/// lack most of them: what a program's cache holds in place of one is never
/// taken for the application's answer.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn what_a_control_lacks_is_read_as_by_calls() {
    let [programs, _] = both_of(&mut MockApp::start_lacking(), None, |page| {
        lines_with(page, 1, &of_uia())
    });
    assert_eq!(programs.calls, 1);
}

/// What reads with one budget after another gave.
#[derive(Debug, Default)]
struct Joined {
    /// The budgets tried, and those with which programs read every line.
    budgets: u32,
    alone: u32,
    /// The highest budget with which the calls read a line.
    by_calls: u32,
    /// The most programs one read took.
    most: u32,
    /// The first difference from the calls' answer, with the budgets it had.
    wrong: BTreeMap<(Option<String>, Option<String>), Vec<u32>>,
}

/// How many mockapps a page is read in at once.
const AT_ONCE: usize = 6;

/// The lines of the page `start` opens, by calls, and by programs lent each of
/// `budgets` at most, up to one with which each of the `lines` is one program:
/// the same answer, wherever two runs join. Under a budget that is too small to
/// begin a line the calls read it, which says nothing of a join.
fn joined(start: fn() -> MockApp, lines: u32, budgets: &StepBy<Range<u32>>) {
    let reads = std::thread::scope(|scope| {
        let share = |first| {
            let mine = budgets.clone().skip(first).step_by(AT_ONCE);
            scope.spawn(move || joined_in(&start(), lines, mine))
        };
        let shares: Vec<_> = (0..AT_ONCE).map(share).collect();
        let mut all = Joined::default();
        for share in shares {
            let read = share.join().expect("its reads");
            all.budgets += read.budgets;
            all.alone += read.alone;
            all.by_calls = all.by_calls.max(read.by_calls);
            all.most = all.most.max(read.most);
            for (difference, budgets) in read.wrong {
                all.wrong.entry(difference).or_default().extend(budgets);
            }
        }
        all
    });
    println!(
        "RESULT {lines} lines, {} budgets, {} by programs alone, all above {}; at most {} programs",
        reads.budgets, reads.alone, reads.by_calls, reads.most
    );
    assert!(reads.wrong.is_empty(), "{:#?}", reads.wrong);
    assert!(reads.alone > 10 && reads.most > lines, "{reads:?}");
}

fn joined_in(app: &MockApp, count: u32, budgets: impl Iterator<Item = u32>) -> Joined {
    let mut reader = Reader::new();
    let found = reader.keep(vec![path(window(app), &[StepMove::LastChild], &[])]);
    let page = || {
        let page = Subject::from(&element(found.last().expect("the page's outcome")));
        lines(page, u16::try_from(count).expect("few lines") + 1)
    };
    let by_calls: Driver = Box::new(|platform, mut segment| segment.run_calls(platform, 0));
    let expected = whole(&timed(&reader, page(), by_calls).read);
    let mut joined = Joined::default();
    for budget in budgets {
        let fell = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&fell);
        let within: Driver = Box::new(move |platform, segment| {
            platform.lend_at_most(budget);
            let (ran, lines) = logged(|| run_segment(platform, segment));
            let fell = lines
                .into_iter()
                .filter(|line| line.kind == LineKind::UiaClassicFallback);
            *seen.lock().expect("held by no other") = fell.collect();
            ran
        });
        let way = timed(&reader, page(), within);
        let fell = fell.lock().expect("held by no other");
        for line in fell.iter() {
            let line = format!("{line:?}");
            let small = ["nothing to go on", "more controls than a run has room for"];
            let small = small.iter().any(|why| line.contains(why));
            assert!(small, "lent {budget}: {line}");
        }
        joined.budgets += 1;
        if fell.is_empty() {
            joined.alone += 1;
            joined.most = joined.most.max(way.calls);
        } else {
            joined.by_calls = budget;
        }
        let read = whole(&way.read);
        if read != expected {
            let at = (0..=read.len()).find(|at| read.get(*at) != expected.get(*at));
            let [read, expected] =
                [read, expected.clone()].map(|way| at.and_then(|at: usize| way.get(at).cloned()));
            let same = joined.wrong.entry((read, expected)).or_default();
            same.push(budget);
        }
        if fell.is_empty() && way.calls == count {
            break;
        }
    }
    joined
}

/// Two runs of a line join with nothing lost and nothing read otherwise,
/// wherever the first one stopped: each page is read with one budget in 29 up
/// to the whole of its longest line. The program alone is read with every one
/// (`contract/fields.rs`).
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn joins() {
    joined(MockApp::start_joins, 6, &(300..9_900).step_by(29));
}

/// The same of the page as Edge gives it, and of the nested one.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn joins_of_pages() {
    joined(MockApp::start_page, 8, &(300..9_900).step_by(29));
    joined(MockApp::start_nested, 2, &(300..9_900).step_by(29));
}

/// The same of the lines of many links, with one budget in 390.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn joins_of_links() {
    joined(MockApp::start_links, 4, &(600..9_900).step_by(390));
}

/// A line of 30 links is one program and one of 130 is four, joined where one
/// stopped; 60 in a group are two, joined inside it; with the answer of the calls.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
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
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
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
