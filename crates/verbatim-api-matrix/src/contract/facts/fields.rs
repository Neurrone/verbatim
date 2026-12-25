//! The program that reads a range with its controls and formatting
//! (`verbatim_live::fields`), over the lines of mockapp's page: what the calls
//! read of each (`uia/step_read_text_with_formatting.rs`), and no more
//! instructions than it charges itself.

use std::collections::{BTreeMap, BTreeSet};

use verbatim_live::fields::{Registers, end, least, piece, walk};
use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::FormattedTextNodeRef;
use verbatim_protocol::peer::batch::ReadSet;
use verbatim_reader_rules_rewrite::values::cache_for;
use verbatim_uia_rops::{Builder, Outcome, Value, counting, kind};
use verbatim_windows_calls::api::program::{
    FieldPiece, Fields, FieldsEnd, FieldsFrame, FieldsFrom, FieldsPlace, Spot,
};
use verbatim_windows_calls::api::uia::{UiaAttributeId, UiaPropertyId};
use windows::Win32::UI::Accessibility::{
    AnnotationType_SpellingError, IUIAutomationTextRange, UIA_AnnotationTypesAttributeId,
    UIA_AutomationIdPropertyId, UIA_FontWeightAttributeId, UIA_RuntimeIdPropertyId,
    UIA_TableItemRowHeaderItemsPropertyId,
};

use super::{Page, TEXT, range, runtime_id, span, text};
use crate::common::MockApp;
use crate::uia::step_read_text_with_formatting::of_uia;

/// What runs read of one range, each after the first where the last stopped.
#[derive(Default)]
struct Read {
    /// Its pieces in words: `<` where a control starts, `~<` where it had
    /// started, `=` for a leaf, `>` and `>~` where one ends or goes on, `*`
    /// before bold or misspelled text.
    said: Vec<String>,
    /// Each run's instructions, executed where they are counted, and charged.
    runs: Vec<(Option<u32>, i32)>,
    /// Whether it was read to its end.
    whole: bool,
    /// Where the first run stopped: its pieces, and each range it was reading
    /// with its next child.
    stop: (Vec<String>, Vec<u32>),
}

/// Runs the program over `at` of the page's text, lent `lent` instructions, and
/// another where each stops.
fn read(page: &Page, at: (i32, i32), lent: i32) -> Read {
    read_by(page, at, PLAIN, (lent, lent), true)
}

/// The id of each control, and whether text is bold.
const PLAIN: (&[i32], &[i32]) = (
    &[UIA_AutomationIdPropertyId.0],
    &[UIA_FontWeightAttributeId.0],
);

/// The id of each control, and which text is misspelled.
const SPELLED: (&[i32], &[i32]) = (
    &[UIA_AutomationIdPropertyId.0],
    &[UIA_AnnotationTypesAttributeId.0],
);

/// What is asked of a header, for a control read with its headers' texts.
fn headers(properties: &[i32]) -> Vec<UiaPropertyId> {
    if !properties.contains(&UIA_TableItemRowHeaderItemsPropertyId.0) {
        return Vec::new();
    }
    let asked = [
        PropertyId::Name,
        PropertyId::Value,
        PropertyId::Description,
        PropertyId::HasTextPattern,
    ];
    cache_for(&ReadSet::<FormattedTextNodeRef>::of_an_element(&asked).of_uia())
}

/// What a program is asked, from the start of a range it is given.
fn asked((properties, attributes): (&[i32], &[i32]), lent: i32) -> Fields {
    Fields {
        from: FieldsFrom::Start(Spot::Start),
        properties: properties.iter().copied().map(UiaPropertyId).collect(),
        headers: headers(properties),
        attributes: attributes.iter().copied().map(UiaAttributeId).collect(),
        lent: u32::try_from(lent).expect("a count"),
    }
}

/// The same with what is `asked`, each run `counted` or not. It ends early where
/// a run reads nothing.
fn read_by(
    page: &Page,
    at: (i32, i32),
    what: (&[i32], &[i32]),
    lent: (i32, i32),
    counted: bool,
) -> Read {
    read_changing(page, at, what, lent, counted, &mut || {})
}

/// The same, with what is `done` before each run after the first.
fn read_changing(
    page: &Page,
    at: (i32, i32),
    what: (&[i32], &[i32]),
    (first, after): (i32, i32),
    counted: bool,
    done: &mut dyn FnMut(),
) -> Read {
    let mut lent = first;
    let mut all = Read::default();
    let mut asked = asked(what, lent);
    let mut ranges: Vec<IUIAutomationTextRange> = Vec::new();
    // Each control open: whether it goes on, and its runtime id.
    let mut open: Vec<(bool, Vec<i32>)> = Vec::new();
    loop {
        if counted {
            counting::start();
        }
        let mut b = Builder::new();
        let within = text(&mut b, &page.document);
        let imported: Vec<_> = ranges
            .iter()
            .map(|range| b.import_text_range(range))
            .collect();
        let spot = |b: &mut Builder, spot| match spot {
            Spot::Imported(place) => imported[place],
            Spot::Start | Spot::End | Spot::Step(..) => range(b, &within, at),
        };
        let out = walk(&mut b, (within.element, within.pattern), spot, &asked);
        let ran = b
            .finish()
            .execute()
            .unwrap_or_else(|error| panic!("the program failed: {error:?}"));
        let unspent = ran.get(out.left).expect("what is left");
        let counts = counting::stop().into_iter().flatten().next();
        all.runs.push((counts, lent - unspent));
        let said = all.said.len();
        say(&ran, &out, &mut open, &mut all.said);
        if all.runs.len() == 1 {
            all.stop.0.clone_from(&all.said);
        }
        match end(ran.get(out.ended).expect("an end")) {
            Some(FieldsEnd::Whole) => {
                all.said
                    .extend(open.iter().rev().map(|(later, _)| over(*later)));
                all.whole = true;
                return all;
            }
            Some(FieldsEnd::NoRoom) if all.said.len() > said => {}
            Some(FieldsEnd::NoRoom | FieldsEnd::TooDeep) => return all,
            other => panic!("{other:?} of a page whose controls have ids"),
        }
        ranges = vec![ran.get(out.reached).expect("a range").expect("no null")];
        let frames = ran.get::<kind::Array>(out.frames).expect("a list");
        let frames = frames.into_iter().map(|frame| {
            let Value::Array(frame) = frame else {
                panic!("{frame:?} is no place");
            };
            let [
                Value::TextRange(range),
                Value::Uint(next),
                Value::Uint(size),
            ] = &frame[..]
            else {
                panic!("{frame:?} is no place");
            };
            ranges.push(range.clone());
            FieldsFrame {
                range: Spot::Imported(ranges.len() - 1),
                next: *next,
                size: *size,
            }
        });
        let frames: Vec<_> = frames.collect();
        if all.runs.len() == 1 {
            all.stop.1 = frames.iter().map(|frame| frame.next).collect();
        }
        done();
        lent = after;
        asked.lent = u32::try_from(lent).expect("a count");
        asked.from = FieldsFrom::Stopped(FieldsPlace {
            reached: Spot::Imported(0),
            open: open.iter().map(|(_, id)| id.clone()).collect(),
            frames,
        });
    }
}

fn over(later: bool) -> String {
    if later { ">~" } else { ">" }.to_owned()
}

/// Adds what one run read, in words.
fn say(ran: &Outcome, out: &Registers, open: &mut Vec<(bool, Vec<i32>)>, said: &mut Vec<String>) {
    let list = |of| ran.get::<kind::Array>(of).expect("a list").into_iter();
    let (mut elements, mut texts, mut formats) =
        (list(out.elements), list(out.texts), list(out.formats));
    for piece in list(out.pieces) {
        said.push(match kind_of(&piece) {
            FieldPiece::Run => {
                let text = match texts.next() {
                    Some(Value::String(units)) => {
                        String::from_utf16(&units).expect("whole characters")
                    }
                    Some(Value::Null) => String::new(),
                    other => panic!("{other:?} is no text"),
                };
                match formats.next() {
                    Some(Value::Array(values)) => match values.as_slice() {
                        [Value::Int(700), ..] => format!("*{text}"),
                        [Value::Array(kinds)] if kinds.iter().any(misspelled) => {
                            format!("*{text}")
                        }
                        [_, ..] => text,
                        other @ [] => panic!("{other:?} are not the values asked"),
                    },
                    Some(Value::Int(_)) => format!("?{text}"),
                    other => panic!("{other:?} is no format"),
                }
            }
            FieldPiece::End => over(open.pop().expect("a control open").0),
            FieldPiece::Start {
                earlier,
                leaf,
                empty,
                later,
            } => {
                let Some(Value::Element(element)) = elements.next() else {
                    panic!("no element for a control");
                };
                open.push((later, runtime_id(element.with_defaults())));
                format!(
                    "{}{}{}",
                    if earlier { "~" } else { "" },
                    if leaf { "=" } else { "<" },
                    cached_id(element.with_defaults()) + if empty { " empty" } else { "" }
                )
            }
        });
    }
}

fn misspelled(kind: &Value) -> bool {
    matches!(kind, Value::Int(kind) if *kind == AnnotationType_SpellingError.0)
}

fn kind_of(value: &Value) -> FieldPiece {
    let Value::Int(code) = value else {
        panic!("{value:?} is no piece");
    };
    piece(*code).unwrap_or_else(|| panic!("{code} is no piece"))
}

#[expect(unsafe_code, reason = "a raw COM call on a live element")]
fn cached_id(element: &windows::Win32::UI::Accessibility::IUIAutomationElement) -> String {
    // SAFETY: a live element, the property cached by the program.
    let id = unsafe { element.CachedAutomationId() };
    id.expect("the id the program cached").to_string()
}

/// Each line as the calls read it, with the instructions each takes, counted,
/// within those it charges.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn each_line_is_read_as_by_calls() {
    let app = MockApp::start_page();
    let page = Page::of(app.window());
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
    let mut wrong = Vec::new();
    for (line, expected) in TEXT.split_inclusive('\n').zip(expected) {
        let read = read(&page, span(line), 10_000);
        println!("RESULT {line:?}: {:?}", read.runs);
        assert!(read.whole && read.runs.len() == 1);
        within(&read, 10_000);
        if read.said != expected {
            wrong.push(read.said);
        }
    }
    assert_eq!(wrong, Vec::<Vec<String>>::new());
}

/// That each run executed no more than it charged, and charged no more than it
/// was lent.
fn within(read: &Read, lent: i32) {
    let kept = |(executed, charged): &(Option<u32>, i32)| {
        *charged <= lent && executed.is_none_or(|ran| i64::from(ran) <= i64::from(*charged))
    };
    assert!(read.runs.iter().all(kept), "lent {lent}: {:?}", read.runs);
}

/// Texts of equal formatting that nothing separates, which a join leaves, made
/// one.
fn merged(said: &[String]) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for piece in said {
        let marked = |piece: &str| piece.starts_with(['<', '~', '=', '>']);
        let bold = |piece: &str| piece.starts_with('*');
        match all.last_mut() {
            Some(last) if !marked(last) && !marked(piece) && bold(last.as_str()) == bold(piece) => {
                last.push_str(piece.trim_start_matches('*'));
            }
            _ => all.push(piece.clone()),
        }
    }
    all
}

/// Lent too few instructions for a line, the program stops, and those after it
/// go on: together they read what one would, each within what it is lent.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_run_with_no_more_room_leaves_the_rest_to_the_next() {
    let app = MockApp::start_page();
    let page = Page::of(app.window());
    let mut most = 0;
    for line in TEXT.split_inclusive('\n') {
        let all = merged(&read(&page, span(line), 10_000).said);
        for lent in (least(&asked(PLAIN, 0))..900).step_by(25) {
            let read = read(&page, span(line), lent);
            within(&read, lent);
            if read.whole {
                most = most.max(read.runs.len());
                assert_eq!(merged(&read.said), all, "{line:?} at {lent}");
            }
        }
    }
    println!("RESULT at most {most} runs");
    assert!(most > 2, "{most}");
}

/// The text of `fixtures/joins.json`, and of `fixtures/nested.json`.
const JOINS: &str = "aaa bbb ccc ddd mixed eee\ng0 g1 g2 glast after\n\
    n0 n1 n2 nlast past\nin bolder! x i0 yz i1 w v\nw0 w1\nw2 w3 end";
const NESTED: &str = "abc def ghi\nplain";

/// Each line of the page `start` opens, whose text is `text`, joined at every
/// place where a run can stop: the runs read what one does. A run lent more reads
/// at least as far, since what it is lent only decides where it stops, so two
/// budgets that stop at one place leave nothing to try between them.
fn joined_anywhere(start: fn() -> MockApp, text: &str, what: (&[i32], &[i32])) {
    let app = start();
    let page = Page::of(app.window());
    let mut from = 0;
    for line in text.split_inclusive('\n') {
        let to = from + i32::try_from(line.encode_utf16().count()).expect("a short line");
        let (stops, reads) = joined_in(&page, line, (from, to), what);
        println!("RESULT {line:?}: {stops} places, by {reads} reads");
        from = to;
    }
}

/// How many places a run of `line` stops at, each joined, and how many reads
/// found them.
fn joined_in(page: &Page, line: &str, at: (i32, i32), what: (&[i32], &[i32])) -> (usize, usize) {
    let whole = read_by(page, at, what, (10_000, 10_000), true);
    assert!(whole.whole && whole.runs.len() == 1, "{line:?}");
    let all = merged(&whole.said);
    let words = all
        .iter()
        .filter(|piece| !piece.starts_with(['<', '~', '=', '>']));
    let words: String = words.map(|piece| piece.trim_start_matches('*')).collect();
    assert_eq!(words, line);
    let mut reads = 0;
    // One that stops before it reads anything has no other after it.
    let mut stopped = |lent, after| {
        reads += 1;
        let read = read_by(page, at, what, (lent, after), false);
        if read.whole {
            assert_eq!(
                merged(&read.said),
                all,
                "{line:?} lent {lent}, then {after}"
            );
        } else {
            assert!(
                after < 10_000 || read.runs.len() == 1,
                "{line:?} lent {lent}"
            );
        }
        read
    };
    let least = least(&asked(what, 0));
    // What the whole read is charged is enough for it, but for the room its last
    // pass asks for.
    let most = whole.runs[0].1 + 400;
    let one = stopped(most, 10_000);
    assert_eq!(one.runs.len(), 1, "{line:?} lent {most}");
    let mut stops = BTreeSet::new();
    let mut between = vec![(least, most)];
    let mut tried = BTreeMap::new();
    while let Some((low, high)) = between.pop() {
        for lent in [low, high] {
            tried
                .entry(lent)
                .or_insert_with(|| stopped(lent, 10_000).stop);
        }
        stops.insert(tried[&low].clone());
        stops.insert(tried[&high].clone());
        let middle = i32::midpoint(low, high);
        if tried[&low] != tried[&high] && middle > low {
            between.extend([(low, middle), (middle, high)]);
        }
    }
    // The least with which every run goes on: joined at the most places at once.
    let small = (least..most)
        .step_by(20)
        .find(|lent| stopped(*lent, *lent).whole);
    assert!(small.is_some(), "{line:?}");
    (stops.len(), reads)
}

/// Two runs of a line join with nothing lost and nothing read otherwise,
/// wherever the first one stopped, and so do the many of a line read with as
/// little as reads it at all.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn runs_joined_anywhere_lose_nothing() {
    joined_anywhere(MockApp::start_joins, JOINS, PLAIN);
    joined_anywhere(MockApp::start_page, TEXT, PLAIN);
    joined_anywhere(MockApp::start_nested, NESTED, PLAIN);
}

/// The same of a line that is split because its whole answers a word's
/// misspelling, a run stopping inside the split.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn runs_joined_inside_an_annotations_split_lose_nothing() {
    let app = MockApp::start_annotated();
    let page = Page::of(app.window());
    let line = "one wrongg two link\n";
    let at = (0, i32::try_from(line.len()).expect("a short line"));
    let said = read_by(&page, at, SPELLED, (10_000, 10_000), false).said;
    // One mockapp at a time.
    drop(app);
    let said = merged(&said);
    assert_eq!(
        said,
        ["one ", "*wrongg", " two ", "<link", "link", ">", "\n"]
    );
    joined_anywhere(
        MockApp::start_annotated,
        "one wrongg two link\nfine\n",
        SPELLED,
    );
}

/// A page that lists fewer controls than when the run before stopped: the next
/// run reads nothing, since the place it was left at says nothing of the new
/// list, and the calls then read the unit.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_page_changed_between_two_runs_is_read_no_further() {
    let line = JOINS.split_inclusive('\n').nth(1).expect("the second line");
    let from = JOINS.find(line).expect("its place");
    let [from, to] = [from, from + line.len()].map(|at| i32::try_from(at).expect("a short text"));
    let mut stopped = 0;
    for lent in (0..).step_by(20) {
        let mut app = MockApp::start_joins();
        let page = Page::of(app.window());
        let lent = least(&asked(PLAIN, 0)) + lent;
        let same = read_by(&page, (from, to), PLAIN, (lent, 10_000), false);
        if same.whole && same.runs.len() == 1 {
            break;
        }
        // The first run stopped among the group's links, of which one goes.
        if same.stop.1.len() < 2 {
            continue;
        }
        let read = read_changing(&page, (from, to), PLAIN, (lent, 10_000), false, &mut || {
            app.apply("unlink g0");
        });
        assert!(!read.whole, "lent {lent}: {:?}", read.said);
        assert_eq!(
            (read.runs.len(), &read.said),
            (2, &same.stop.0),
            "lent {lent}"
        );
        stopped += 1;
    }
    println!("RESULT {stopped} places");
    assert!(stopped > 1, "{stopped}");
}

/// A runtime id as text is that of a list of its numbers, by which a run knows
/// the controls that the one before it left open.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_runtime_id_is_known_by_its_numbers() {
    let app = MockApp::start_page();
    let page = Page::of(app.window());
    let mut b = Builder::new();
    let within = text(&mut b, &page.document);
    let id = b.property_or_default(within.element, UIA_RuntimeIdPropertyId.0);
    let numbers = b.new_array();
    for number in runtime_id(&page.document) {
        let number = b.int(number);
        b.array_append(numbers, number);
    }
    let [id, numbers] = [b.stringify(id), b.stringify(numbers)];
    let same = b.equal(id, numbers);
    let same = b.add_to_results(same);
    let ran = b.finish().execute().expect("the program");
    assert!(ran.get(same).expect("whether they are one"));
}

/// About what a program may execute.
const LENT: i32 = 9_800;

/// What Core asks of each run of text by NVDA's settings as they come: the
/// language, annotations, the style and links.
const SPOKEN: [i32; 4] = [40004, 40031, 40034, 40035];

/// The properties that Core's `TextControl` leaves out.
const OF_NO_CONTROL_OF_A_TEXT: [PropertyId; 6] = [
    PropertyId::Rect,
    PropertyId::Suggestions,
    PropertyId::ItemStatus,
    PropertyId::LiveSetting,
    PropertyId::LegacyState,
    PropertyId::LegacyDescription,
];

/// What the cache of a text's control holds for every property that UI Automation
/// answers, but those that Core asks of no control of a text.
fn of_a_control() -> Vec<i32> {
    let asked = of_uia()
        .into_iter()
        .filter(|id| !OF_NO_CONTROL_OF_A_TEXT.contains(id));
    let set = ReadSet::<FormattedTextNodeRef>::of_an_element(&asked.collect::<Vec<_>>());
    cache_for(&set.of_uia())
        .into_iter()
        .map(|id| id.0)
        .collect()
}

/// What reading a cell's headers and a combo box's selected item executes is
/// charged, whatever is left of what the program is lent.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn what_is_read_by_others_is_charged() {
    let app = MockApp::start_cells();
    let page = Page::of(app.window());
    let properties = of_a_control();
    for lent in [LENT, 4_000, 3_000] {
        let read = read_by(&page, (0, 18), (&properties, &SPOKEN), (lent, lent), true);
        println!("RESULT cells lent {lent}: {:?}", read.runs);
        assert!(read.whole, "lent {lent}");
        within(&read, lent);
    }
}

/// The runs that a line of 1, 30 and 130 links takes, with the instructions
/// executed and charged, asked as Core asks and lent as much as a program may.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_line_of_many_links_is_read_in_few_runs() {
    let app = MockApp::start_links();
    let page = Page::of(app.window());
    let properties = of_a_control();
    println!("RESULT {} properties", properties.len());
    let mut at = 0;
    for links in [1_usize, 30, 130] {
        let words = (1..=links).map(|link| format!("link{link}"));
        let line = words.collect::<Vec<_>>().join(" ") + if links == 130 { "" } else { "\n" };
        let place = (at, at + i32::try_from(line.len()).expect("a short line"));
        at = place.1;
        for lent in [LENT, 4_500] {
            let read = read_by(
                &page,
                place,
                (&properties, &SPOKEN),
                (lent, lent),
                lent < LENT,
            );
            println!(
                "RESULT {links} links lent {lent}: {} runs, {:?}",
                read.runs.len(),
                read.runs
            );
            assert!(read.whole, "a run of {links} links went on by nothing");
            let starts = read.said.iter().filter(|piece| piece.contains('<')).count();
            let texts = read
                .said
                .iter()
                .filter(|piece| !piece.starts_with(['<', '~', '>']));
            assert_eq!(texts.cloned().collect::<String>(), line);
            assert_eq!(starts, links);
            within(&read, lent);
            if lent == LENT {
                assert_eq!(read.runs.len(), if links == 130 { 4 } else { 1 });
            }
        }
    }
}
