//! The program that reads a range with its controls and formatting
//! (`verbatim_live::fields`), over the lines of mockapp's page: what the calls
//! read of each (`uia/step_read_text_with_formatting.rs`), and no more
//! instructions than it charges itself.

use verbatim_live::fields::{
    Asked, EARLIER, EMPTY, END_HERE, END_LATER, LEAF, RUN, Registers, START, walk,
};
use verbatim_uia_rops::{Builder, Value, counting, kind};
use windows::Win32::UI::Accessibility::{UIA_AutomationIdPropertyId, UIA_FontWeightAttributeId};

use super::facts::{Page, TEXT, range, span, text};
use crate::common::MockApp;

/// What a run read of one line.
struct Read {
    /// Its pieces in words: `<` where a control starts, `~<` where it had
    /// started, `=` for a leaf, `>` and `>~` where one ends or goes on, `*`
    /// before bold text.
    said: Vec<String>,
    whole: bool,
    clean: usize,
    rest: Option<String>,
    charged: i32,
}

/// Runs the program over `at` of the page's text, lent `lent` instructions.
fn read(page: &Page, at: (i32, i32), lent: i32) -> Read {
    let mut b = Builder::new();
    let within = text(&mut b, &page.document);
    let part = range(&mut b, &within, at);
    let asked = Asked {
        properties: &[UIA_AutomationIdPropertyId.0],
        attributes: &[UIA_FontWeightAttributeId.0],
    };
    let out = walk(&mut b, (within.element, within.pattern), part, asked, lent);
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
        rest_text,
        ..
    } = out;
    let list = |of| ran.get::<kind::Array>(of).expect("a list").into_iter();
    let (mut elements, mut texts, mut formats) = (list(elements), list(texts), list(formats));
    let said = list(pieces).map(|piece| match piece_code(&piece) {
        RUN => {
            let text = match texts.next() {
                Some(Value::String(text)) => text,
                Some(Value::Null) => String::new(),
                other => panic!("{other:?} is no text"),
            };
            match formats.next() {
                Some(Value::Array(values)) => match values.as_slice() {
                    [Value::Int(700)] => format!("*{text}"),
                    [_] => text,
                    other => panic!("{other:?} are not the values asked"),
                },
                Some(Value::Int(_)) => format!("?{text}"),
                other => panic!("{other:?} is no format"),
            }
        }
        END_HERE => ">".to_owned(),
        END_LATER => ">~".to_owned(),
        start if start >= START => {
            let has = |flag| (start - START) & flag != 0;
            assert!(!has(EMPTY), "no control of the page is empty");
            format!(
                "{}{}{}",
                if has(EARLIER) { "~" } else { "" },
                if has(LEAF) { "=" } else { "<" },
                match elements.next() {
                    Some(Value::Element(element)) => cached_id(&element),
                    other => panic!("{other:?} is no element"),
                }
            )
        }
        other => panic!("{other} is no piece"),
    });
    Read {
        said: said.collect(),
        whole: ran.get(whole).expect("whether it is whole"),
        clean: usize::try_from(ran.get(clean).expect("a count")).expect("a count"),
        rest: ran.get(rest_text).ok(),
        charged: lent - ran.get(left).expect("what is left"),
    }
}

fn piece_code(piece: &Value) -> i32 {
    let Value::Int(code) = piece else {
        panic!("{piece:?} is no piece");
    };
    *code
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
        assert!(read.whole && read.rest.as_deref().unwrap_or("").is_empty());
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
        for lent in (900..2_000).step_by(50) {
            let read = read(&page, span(line), lent);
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
            let rest = read.rest.expect("the text left");
            assert_eq!(words + &rest, line, "at {lent}");
            places.insert((line, read.clean));
        }
    }
    println!("RESULT stops at {places:?}");
    assert!(places.iter().any(|(_, clean)| *clean > 0), "{places:?}");
}
