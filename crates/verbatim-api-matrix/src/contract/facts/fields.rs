//! The program that reads a range with its controls and formatting
//! (`verbatim_reader_live::fields`), over the lines of mockapp's pages: runs joined
//! read what one does, each in no more instructions than it charges itself.
//! That one reads what the calls do is
//! `contract/step_read_text_with_formatting.rs`'s.

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

use verbatim_core::features::TextControl;
use verbatim_model::{FormatSet, TextUnit};
use verbatim_protocol::peer::batch::{Op, Point};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::step::{ReadTextWithFormatting, Step as _};
use verbatim_reader_live::fields::{Registers, end, least, piece, walk};
use verbatim_reader_rules::programs::asked::attributes_of;
use verbatim_reader_rules::programs::table::LIMIT;
use verbatim_reader_rules::values::cache_for;
use verbatim_uia::variant_string;
use verbatim_uia_rops::{Builder, Outcome, Value, counting, kind};
use verbatim_windows_calls::api::program::{
    FieldPiece, Fields, FieldsEnd, FieldsFrame, FieldsFrom, FieldsPlace, Spot,
};
use verbatim_windows_calls::api::uia::{UiaAttributeId, UiaPropertyId};
use windows::Win32::UI::Accessibility::{
    AnnotationType_SpellingError, IUIAutomationTextRange, UIA_AnnotationTypesAttributeId,
    UIA_AutomationIdPropertyId, UIA_FontWeightAttributeId, UIA_ForegroundColorAttributeId,
    UIA_RuntimeIdPropertyId, UIA_StrikethroughStyleAttributeId,
};

use super::{Page, TEXT, cached, range, runtime_id, text};
use crate::common::MockApp;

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

/// What a program is asked, from the start of a range it is given.
fn asked((properties, attributes): (&[i32], &[i32]), lent: i32) -> Fields {
    Fields {
        from: FieldsFrom::Start(Spot::Start),
        properties: properties.iter().copied().map(UiaPropertyId).collect(),
        attributes: attributes.iter().copied().map(UiaAttributeId).collect(),
        lent: u32::try_from(lent).expect("a count"),
    }
}

/// Runs the program over `at` of the page's text, asked `what`, the first run lent
/// the first count of instructions and the others the second, each `counted` or not.
/// It ends early where a run reads nothing.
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

/// The automation id that the program cached with `element`, empty for none.
fn cached_id(element: &windows::Win32::UI::Accessibility::IUIAutomationElement) -> String {
    let id = cached(element, UIA_AutomationIdPropertyId).expect("the id the program cached");
    variant_string(&id).unwrap_or_default()
}

/// That each run executed no more than it charged, and charged no more than it
/// was lent, the first run its own count and the others theirs.
fn within(read: &Read, (first, after): (i32, i32)) {
    for (run, (executed, charged)) in read.runs.iter().enumerate() {
        let lent = if run == 0 { first } else { after };
        let kept =
            *charged <= lent && executed.is_none_or(|ran| i64::from(ran) <= i64::from(*charged));
        assert!(kept, "run {run} lent {lent}: {:?}", read.runs);
    }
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

/// The text of `fixtures/joins.json`, and of `fixtures/nested.json`.
const JOINS: &str = "aaa bbb ccc ddd mixed eee\ng0 g1 g2 glast after\n\
    n0 n1 n2 nlast past\nin bolder! x i0 yz i1 w v\nw0 w1\nw2 w3 end";
const NESTED: &str = "abc def ghi\nplain";
/// The text of `fixtures/faulty.json`.
const FAULTY: &str = "one two\nthree four five six\ngo on\nand on\ng1\ng2\n\
    no range range\nin deep it\na leaf b\nc d e f g\np q r s t\nu v w x\nplain";

/// Each line of the page `start` opens, whose text is `text`, joined at every
/// place where its first run can stop, and by runs lent equally: they read what one
/// run does. A first run lent more reads at least as far, since what it is lent
/// only decides where it stops, so two budgets that stop it at one place leave
/// nothing to try between them. That says nothing of the runs after it, each of
/// which starts where the last stopped, so of equal budgets many are tried. Gives
/// the most runs that a line took.
fn joined_anywhere(start: fn() -> MockApp, text: &str, what: (&[i32], &[i32])) -> usize {
    let app = start();
    let page = Page::of(app.window());
    let (mut from, mut most) = (0, 0);
    for line in text.split_inclusive('\n') {
        let to = from + i32::try_from(line.encode_utf16().count()).expect("a short line");
        let (stops, reads, runs) = joined_in(&page, line, (from, to), what);
        println!("RESULT {line:?}: {stops} places, by {reads} reads, in at most {runs} runs");
        from = to;
        most = most.max(runs);
    }
    most
}

/// How many places a run of `line` stops at, each joined, how many reads found
/// them, and how many equal runs read it with the least that reads it at all.
fn joined_in(
    page: &Page,
    line: &str,
    at: (i32, i32),
    what: (&[i32], &[i32]),
) -> (usize, usize, usize) {
    let whole = read_by(page, at, what, (10_000, 10_000), true);
    assert!(whole.whole && whole.runs.len() == 1, "{line:?}");
    println!("RESULT {line:?} whole: {:?}", whole.runs);
    within(&whole, (10_000, 10_000));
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
        let read = read_by(page, at, what, (lent, after), true);
        within(&read, (lent, after));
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
    // Equal runs, from the least that reads the line at all to the first that reads
    // it in one: each budget joins them at places of its own.
    let mut runs = None;
    for lent in (least..=most).step_by(20) {
        let read = stopped(lent, lent);
        if read.whole {
            if runs.is_none() {
                // The product's own form, which counts nothing, by the most runs.
                let own = read_by(page, at, what, (lent, lent), false);
                assert_eq!(own.said, read.said, "{line:?} lent {lent}");
                runs = Some(read.runs.len());
            }
            if read.runs.len() == 1 {
                break;
            }
        }
    }
    let runs = runs.unwrap_or_else(|| panic!("no equal runs read {line:?}"));
    (stops.len(), reads, runs)
}

/// Two runs of a line join with nothing lost and nothing read otherwise,
/// wherever the first one stopped, and so do the many of a line read by equal
/// runs, each within what it is lent.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn runs_joined_anywhere_lose_nothing() {
    joined_anywhere(MockApp::start_joins, JOINS, PLAIN);
    let most = joined_anywhere(MockApp::start_page, TEXT, PLAIN);
    assert!(most > 2, "{most}");
    joined_anywhere(MockApp::start_nested, NESTED, PLAIN);
    joined_anywhere(MockApp::start_faulty, FAULTY, PLAIN);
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
    let mut stops = Vec::new();
    let app = MockApp::start_joins();
    let page = Page::of(app.window());
    for lent in (least(&asked(PLAIN, 0))..).step_by(20) {
        let same = read_by(&page, (from, to), PLAIN, (lent, 10_000), false);
        if same.whole && same.runs.len() == 1 {
            break;
        }
        // The first run stopped among the group's links, of which one goes.
        if same.stop.1.len() >= 2 {
            stops.push((lent, same));
        }
    }
    // One mockapp at a time.
    drop(app);
    println!("RESULT {} places", stops.len());
    assert!(stops.len() > 1, "{}", stops.len());
    for (lent, same) in stops {
        let mut app = MockApp::start_joins();
        let page = Page::of(app.window());
        let read = read_changing(&page, (from, to), PLAIN, (lent, 10_000), false, &mut || {
            app.apply("unlink g0");
        });
        assert!(!read.whole, "lent {lent}: {:?}", read.said);
        assert_eq!(
            (read.runs.len(), &read.said),
            (2, &same.stop.0),
            "lent {lent}"
        );
    }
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

/// What a program may execute, as [`LIMIT`] says it.
const LENT: i32 = LIMIT.cast_signed();

/// What Core asks of a text whose `formats` are told: what the cache of each control
/// in it holds, and the attributes of each run.
fn as_core_asks(formats: FormatSet) -> (Vec<i32>, Vec<i32>) {
    let step = ReadTextWithFormatting::<TextControl> {
        subject: focus_subject(),
        at: Point::Start,
        unit: TextUnit::Line,
        count: 1,
        formats,
        char_offset: false,
        set: PhantomData,
    };
    let Op::ReadTextWithFormatting(asked) = step.op(None) else {
        panic!("a step of another kind");
    };
    let cache = cache_for(&asked.step.controls.of_uia());
    let attributes = attributes_of(asked.step.formats);
    (
        cache.into_iter().map(|id| id.0).collect(),
        attributes.into_iter().map(|id| id.0).collect(),
    )
}

/// What an attribute executes is charged, and what the annotation types do beside it:
/// with either told as well, a line executes no more than it is charged for more. By
/// the line alone, the room that the other charges leave would hide one charged too
/// little, and so would the read of a whole line that has no control in it, which is
/// charged and not made. An attribute executes its most where it is not supported and
/// the line is split down to its characters, each on the first page of its own colour.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn each_attribute_of_a_line_is_charged() {
    let [colour, weight] = [UIA_ForegroundColorAttributeId, UIA_FontWeightAttributeId];
    // One mockapp at a time.
    for (start, at, first, second) in [
        (
            MockApp::start_annotated as fn() -> MockApp,
            (10, 20),
            colour,
            UIA_StrikethroughStyleAttributeId,
        ),
        (
            MockApp::start_page,
            (0, 19),
            weight,
            UIA_AnnotationTypesAttributeId,
        ),
    ] {
        let app = start();
        let page = Page::of(app.window());
        let read = |attributes: &[i32]| {
            let read = read_by(&page, at, (PLAIN.0, attributes), (LENT, LENT), true);
            println!("RESULT {} attributes: {:?}", attributes.len(), read.runs);
            within(&read, (LENT, LENT));
            let (executed, charged) = read.runs[0];
            let executed = i32::try_from(executed.expect("a count")).expect("a count");
            assert!(read.whole && read.runs.len() == 1, "{:?}", read.said);
            (executed, charged, read.said)
        };
        let (one, two) = (read(&[first.0]), read(&[first.0, second.0]));
        assert_eq!(one.2, two.2, "the same runs");
        let more = (two.0 - one.0, two.1 - one.1);
        assert!(more.0 <= more.1, "executed and charged for more: {more:?}");
    }
}

/// What reading a combo box's selected item executes is
/// charged, whatever is left of what the program is lent.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn what_is_read_by_others_is_charged() {
    let app = MockApp::start_cells();
    let page = Page::of(app.window());
    let (properties, attributes) = as_core_asks(FormatSet::BY_DEFAULT);
    for lent in [LENT, 4_000, 3_000] {
        let read = read_by(
            &page,
            (0, 18),
            (&properties, &attributes),
            (lent, lent),
            true,
        );
        println!("RESULT combo boxes lent {lent}: {:?}", read.runs);
        assert!(read.whole, "lent {lent}");
        within(&read, (lent, lent));
    }
}

/// The runs that a line of 1, 30 and 130 links takes, with the instructions
/// executed and charged, asked as Core asks and lent as much as a program may. With each
/// property of a pattern asked of its element, where the pattern tells that it lacks
/// them, 30 links execute 9,574 for 7,804 and 130 take five runs for four. With those
/// whose default is none (`AS_NONE`) asked, 30 links lent 4,500 take three for two.
/// Formats that Core comes to ask add little: a line of one format is asked them once.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_line_of_many_links_is_read_in_few_runs() {
    let app = MockApp::start_links();
    let page = Page::of(app.window());
    let (properties, attributes) = as_core_asks(FormatSet::BY_DEFAULT);
    println!("RESULT {} properties, {attributes:?}", properties.len());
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
                (&properties, &attributes),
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
            within(&read, (lent, lent));
            if lent == LENT {
                assert_eq!(read.runs.len(), if links == 130 { 4 } else { 1 });
            }
        }
    }
}
