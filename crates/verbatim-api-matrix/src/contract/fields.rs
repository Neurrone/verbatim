//! The program that reads a range with its controls and formatting
//! (`verbatim_live::fields`), over the lines of mockapp's page: what the calls
//! read of each (`uia/step_read_text_with_formatting.rs`), and no more
//! instructions than it charges itself.

use verbatim_live::fields::{Registers, least, piece, walk};
use verbatim_uia_rops::{Builder, Reg, Value, counting, kind};
use verbatim_windows_calls::api::program::{FieldPiece, Fields, Spot};
use verbatim_windows_calls::api::uia::{UiaAttributeId, UiaPropertyId};
use windows::Win32::UI::Accessibility::{
    IUIAutomationTextRange, UIA_AutomationIdPropertyId, UIA_FontWeightAttributeId,
};

use super::facts::{Page, TEXT, Text, range, span, text};
use crate::common::MockApp;

/// What a run read of one line.
struct Read {
    /// Its pieces in words: `<` where a control starts, `~<` where it had
    /// started, `=` for a leaf, `>` and `>~` where one ends or goes on, `*`
    /// before bold text.
    said: Vec<String>,
    whole: bool,
    clean: usize,
    /// The range left.
    left: Option<IUIAutomationTextRange>,
    charged: i32,
}

/// Runs the program over `at` of the page's text, lent `lent` instructions.
fn read(page: &Page, at: (i32, i32), lent: i32) -> Read {
    read_by(page, |b, within| range(b, within, at), PLAIN, lent)
}

/// The id of each control, and whether text is bold.
const PLAIN: (&[i32], &[i32]) = (
    &[UIA_AutomationIdPropertyId.0],
    &[UIA_FontWeightAttributeId.0],
);

/// What a program is asked, of a range it is given.
fn asked((properties, attributes): (&[i32], &[i32]), lent: i32) -> Fields {
    Fields {
        range: Spot::Start,
        properties: properties.iter().copied().map(UiaPropertyId).collect(),
        attributes: attributes.iter().copied().map(UiaAttributeId).collect(),
        lent: u32::try_from(lent).expect("a count"),
    }
}

/// The same over the range `at` makes, with what is `asked`.
fn read_by(
    page: &Page,
    at: impl FnOnce(&mut Builder, &Text) -> Reg<kind::TextRange>,
    (properties, attributes): (&[i32], &[i32]),
    lent: i32,
) -> Read {
    let mut b = Builder::new();
    let within = text(&mut b, &page.document);
    let part = at(&mut b, &within);
    let asked = asked((properties, attributes), lent);
    let out = walk(&mut b, (within.element, within.pattern), part, &asked);
    let ran = b
        .finish()
        .execute()
        .unwrap_or_else(|error| panic!("the program failed: {error:?}"));
    let Registers {
        whole,
        left,
        pieces,
        elements,
        texts,
        formats,
        clean,
        rest,
    } = out;
    let list = |of| ran.get::<kind::Array>(of).expect("a list").into_iter();
    let (mut elements, mut texts, mut formats) = (list(elements), list(texts), list(formats));
    let said = list(pieces).map(|piece| match kind_of(&piece) {
        FieldPiece::Run => {
            let text = match texts.next() {
                Some(Value::String(units)) => String::from_utf16(&units).expect("whole characters"),
                Some(Value::Null) => String::new(),
                other => panic!("{other:?} is no text"),
            };
            match formats.next() {
                Some(Value::Array(values)) => match values.as_slice() {
                    [Value::Int(700), ..] => format!("*{text}"),
                    [_, ..] => text,
                    other @ [] => panic!("{other:?} are not the values asked"),
                },
                Some(Value::Int(_)) => format!("?{text}"),
                other => panic!("{other:?} is no format"),
            }
        }
        FieldPiece::End { later } => if later { ">~" } else { ">" }.to_owned(),
        FieldPiece::Start {
            earlier,
            leaf,
            empty,
        } => {
            assert!(!empty, "no control of the page is empty");
            format!(
                "{}{}{}",
                if earlier { "~" } else { "" },
                if leaf { "=" } else { "<" },
                match elements.next() {
                    Some(Value::Element(element)) => cached_id(&element),
                    other => panic!("{other:?} is no element"),
                }
            )
        }
    });
    Read {
        said: said.collect(),
        whole: ran.get(whole).expect("whether it is whole"),
        clean: usize::try_from(ran.get(clean).expect("a count")).expect("a count"),
        left: ran.get(rest).expect("the range left"),
        charged: lent - ran.get(left).expect("what is left"),
    }
}

fn kind_of(value: &Value) -> FieldPiece {
    let Value::Int(code) = value else {
        panic!("{value:?} is no piece");
    };
    piece(*code).unwrap_or_else(|| panic!("{code} is no piece"))
}

#[expect(unsafe_code, reason = "a raw COM call on a live range")]
fn text_of(range: &IUIAutomationTextRange) -> String {
    // SAFETY: a live range the program answered.
    let text = unsafe { range.GetText(-1) };
    text.expect("the text left").to_string()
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
        let (read, counts) = {
            counting::start();
            let read = read(&page, span(line), 10_000);
            (read, counting::stop())
        };
        println!("RESULT {line:?}: {:?} of {} charged", counts, read.charged);
        assert!(read.whole);
        if read.said != expected {
            wrong.push(read.said);
        }
        for count in counts.into_iter().flatten() {
            let charged = u32::try_from(read.charged).expect("a count");
            assert!(
                count <= charged,
                "{line:?}: {count} executed, {charged} charged"
            );
        }
    }
    assert_eq!(wrong, Vec::<Vec<String>>::new());
}

/// Lent too few instructions for a line, the program stops, and the text of the
/// pieces before its last clean place, with the text it says is left, is the
/// line; the pieces before that place are those of the whole read.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_run_with_no_more_room_leaves_the_rest_from_a_clean_place() {
    let app = MockApp::start_page();
    let page = Page::of(app.window());
    let mut places = std::collections::BTreeSet::new();
    for line in TEXT.split_inclusive('\n') {
        let all = read(&page, span(line), 10_000).said;
        for lent in (least(&asked(PLAIN, 0))..650).step_by(25) {
            counting::start();
            let read = read(&page, span(line), lent);
            let executed = counting::stop().into_iter().flatten().next();
            let charged = u32::try_from(read.charged).expect("a count");
            assert!(read.charged <= lent, "{} of {lent}", read.charged);
            assert!(executed.is_some_and(|executed| executed <= charged));
            if read.whole {
                assert_eq!(read.said, all);
                continue;
            }
            let kept = read
                .said
                .get(..read.clean)
                .expect("the place is in what was read");
            assert_eq!(Some(kept), all.get(..read.clean), "{line:?} at {lent}");
            let words: String = kept
                .iter()
                .filter(|piece| !piece.starts_with(['<', '~', '=', '>']))
                .map(|piece| piece.trim_start_matches('*'))
                .collect();
            let rest = text_of(&read.left.expect("the range left"));
            assert_eq!(words + &rest, line, "at {lent}");
            places.insert((line, read.clean));
        }
    }
    println!("RESULT stops at {places:?}");
    assert!(places.iter().any(|(_, clean)| *clean > 0), "{places:?}");
}

/// About what a program may execute.
const LENT: i32 = 9_800;

/// What Core asks of each run of text by NVDA's settings as they come: the
/// language, annotations, the style and links.
const SPOKEN: [i32; 4] = [40004, 40031, 40034, 40035];

/// The runs that a line of 1, 30 and 130 links takes, with the instructions
/// executed and charged, asked as Core asks and lent as much as a program may.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_line_of_many_links_is_read_in_few_runs() {
    let app = MockApp::start_links();
    let page = Page::of(app.window());
    let properties: Vec<i32> = (30_000..30_054).collect();
    let mut at = 0;
    for links in [1_usize, 30, 130] {
        let words = (1..=links).map(|link| format!("link{link}"));
        let line = words.collect::<Vec<_>>().join(" ") + if links == 130 { "" } else { "\n" };
        let place = (at, at + i32::try_from(line.len()).expect("a short line"));
        at = place.1;
        for lent in [LENT, 4_500] {
            let mut said = String::new();
            let (mut runs, mut starts) = (Vec::new(), 0);
            let mut left = None;
            loop {
                if lent < LENT {
                    counting::start();
                }
                let read = read_by(
                    &page,
                    |b, within| match &left {
                        Some(left) => b.import_text_range(left),
                        None => range(b, within, place),
                    },
                    (&properties, &SPOKEN),
                    lent,
                );
                let executed = counting::stop().into_iter().flatten().next();
                let kept = if read.whole {
                    &read.said[..]
                } else {
                    &read.said[..read.clean]
                };
                runs.push((executed, read.charged));
                starts += kept.iter().filter(|piece| piece.contains('<')).count();
                said.extend(
                    kept.iter()
                        .filter(|piece| !piece.starts_with(['<', '~', '>']))
                        .cloned(),
                );
                if read.whole {
                    break;
                }
                assert!(read.clean > 0, "a run of {links} links went on by nothing");
                left = read.left;
            }
            println!(
                "RESULT {links} links lent {lent}: {} runs, {runs:?}",
                runs.len()
            );
            assert_eq!(said, line);
            assert_eq!(starts, links);
            let within = |(executed, charged): &(Option<u32>, i32)| {
                *charged <= lent && executed.is_none_or(|ran| i64::from(ran) <= i64::from(*charged))
            };
            assert!(runs.iter().all(within), "{runs:?}");
            if lent == LENT {
                assert_eq!(runs.len(), if links == 130 { 4 } else { 1 });
            }
        }
    }
}
