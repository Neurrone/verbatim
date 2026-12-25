//! The walk of a line's controls and the split of its text, each range named
//! by the characters it holds, so that every comparison the walk makes of two
//! is answered from them.

use verbatim_model::MAX_CHUNK_BYTES;
use verbatim_protocol::peer::Time;
use verbatim_windows_calls::api::uia::{Endpoint, TextUnit, TreeStep};

use super::super::super::calls_tests::{IN_EDIT, facts};
use super::super::attributes::{FONT_WEIGHT, ids};
use super::{CACHE, END, LINE, Point, START, formats, key, lines, read, units, weighs};
use crate::platform::{CallError, Condition, Value};
use crate::scripted::{Script, el, most};
use crate::values::uia::{AUTOMATION_ID, CONTROL_TYPE, NATIVE_WINDOW};
use verbatim_windows_calls::failure::AppFailure;

/// `UIA_DataItemControlTypeId`.
const DATA_ITEM: i32 = 50029;

/// The weight of a run.
const PLAIN: i32 = 400;
const BOLD: i32 = 700;

/// A range of the line, from its first character to past its last.
#[derive(Clone, Copy)]
struct Span {
    name: &'static str,
    from: i32,
    to: i32,
}

/// An end of a range.
type At = (Span, Endpoint);

impl Span {
    fn new(of: &str, from: i32, to: i32) -> Self {
        let name = format!("{of} {from} to {to}").leak();
        Self { name, from, to }
    }

    fn at((span, end): At) -> i32 {
        match end {
            Endpoint::Start => span.from,
            Endpoint::End => span.to,
        }
    }
}

/// The line itself, whose range the step's read named.
const WHOLE: Span = Span {
    name: "line",
    from: 0,
    to: 10,
};

impl Script {
    /// The comparison of two ends, and its answer.
    fn compared(&mut self, one: At, other: At) -> i32 {
        let apart = Span::at(one) - Span::at(other);
        self.compare(
            el(one.0.name),
            one.1,
            el(other.0.name),
            other.1,
            Ok(i64::from(apart)),
        );
        apart
    }

    /// `span` with `end` moved to `to`, which moves the other along when it
    /// passes it.
    fn cut(&mut self, span: Span, end: Endpoint, to: At) -> Span {
        let at = Span::at(to);
        let (from, past) = match end {
            Endpoint::Start => (at, span.to.max(at)),
            Endpoint::End => (span.from.min(at), at),
        };
        let cut = Span::new("cut", from, past);
        self.set_end(el(span.name), end, el(to.0.name), to.1, Ok(el(cut.name)));
        cut
    }

    /// The text of `span`, of one weight.
    fn run(&mut self, span: Span, weight: i32) {
        weighs(self, span.name, weight);
        self.text_of(span);
    }

    fn text_of(&mut self, span: Span) {
        let at = |place| usize::try_from(place).expect("a place in the line");
        let text = LINE.get(at(span.from)..at(span.to)).expect("a part");
        let text = Ok(units(text));
        self.text(el(span.name), most(MAX_CHUNK_BYTES + 1), text);
    }

    /// The attributes of `span`, whose weight is mixed.
    fn mixed(&mut self, span: Span) {
        let asked = ids(formats());
        let value = |id| match id {
            FONT_WEIGHT => Value::Mixed,
            _ => Value::Absent,
        };
        let values = asked.iter().copied().map(value).collect();
        self.attributes(el(span.name), &asked, Ok(values));
    }

    /// The reads of the child `name` of `frame`, whose range is `range`, up to
    /// its cache, when the frame's read has got to `at`: its range cut to the
    /// frame, none for one that lies outside it.
    fn child(
        &mut self,
        frame: Span,
        at: At,
        (name, id): (&'static str, i32),
        range: Span,
    ) -> Option<Span> {
        self.runtime_id(el(name), key(id));
        self.range_of_child(el("document"), el(name), Ok(Some(el(range.name))));
        if self.compared((range, END), (frame, START)) <= 0
            || self.compared((range, START), (frame, END)) >= 0
        {
            return None;
        }
        let mut within = range;
        if self.compared((within, END), (frame, END)) > 0 {
            within = self.cut(within, END, (frame, END));
        }
        if self.compared((within, START), at) < 0 {
            within = self.cut(within, START, at);
        }
        self.compared((within, START), (within, END));
        self.refresh(el(name), CACHE, Ok(el(name)));
        Some(within)
    }

    /// What is read of a control as it starts, one of `kind`.
    fn started(&mut self, name: &'static str, kind: i32) {
        self.caches(name, NATIVE_WINDOW, &Value::I4(0));
        self.caches(name, CONTROL_TYPE, &Value::I4(kind));
    }

    /// The text of `frame` between `at` and `to`, plain.
    fn between(&mut self, frame: Span, at: At, to: At) {
        let mut cut = self.cut(frame, END, to);
        if at.1 == END {
            cut = self.cut(cut, START, at);
        }
        self.run(cut, PLAIN);
    }

    /// The text of `frame` past its last child, which ends at `at`.
    fn rest(&mut self, frame: Span, at: At) {
        if self.compared(at, (frame, END)) < 0 {
            self.between(frame, at, (frame, END));
        }
    }

    /// The split of `span` by `unit`, whose units end at `ends`, the last at
    /// its end: each piece.
    fn split(&mut self, span: Span, unit: TextUnit, ends: &[i32]) -> Vec<Span> {
        let mut at = self.cut(span, END, (span, START));
        let mut rest = span;
        let mut pieces = Vec::new();
        for end in ends {
            let next = Span::new(&format!("{unit:?} in {}", span.name), *end, *end);
            self.move_by(el(at.name), unit, 1, Ok((el(next.name), 1)));
            at = next;
            if self.compared((at, START), (span, END)) >= 0 {
                break;
            }
            self.compared((at, START), (rest, START));
            pieces.push(self.cut(rest, END, (at, START)));
            rest = self.cut(rest, START, (at, START));
        }
        pieces.push(rest);
        pieces
    }

    /// The line lies in `element`, and the document answers `children` of it.
    fn around(&mut self, element: &'static str, children: &[&'static str]) {
        self.enclosing_element(el("line"), CACHE, Ok(Some(el(element))));
        let children = children.iter().copied().map(el).collect();
        self.children_in_range(el("line"), Ok(children));
    }
}

/// Children answered though they only touch the range are not in it: one that
/// ends where it starts, and one that starts where it ends, past which no
/// child is asked for.
#[test]
fn a_child_that_only_touches_the_range_is_left_out() {
    let (read, _) = read(None, |script| {
        script.around("document", &["before", "after", "last"]);
        let before = Span::new("before", -3, 0);
        assert!(
            script
                .child(WHOLE, (WHOLE, START), ("before", 2), before)
                .is_none()
        );
        let after = Span::new("after", 10, 12);
        assert!(
            script
                .child(WHOLE, (WHOLE, START), ("after", 3), after)
                .is_none()
        );
        script.rest(WHOLE, (WHOLE, START));
    });
    assert_eq!(read, [LINE]);
}

/// A control around the line which has no range ends the walk up, and the last
/// one found is left out with it, as NVDA takes it for the text's own
/// (`NVDAObjects/UIA/__init__.py` 825).
#[test]
fn a_control_around_with_no_range_ends_the_walk_up() {
    let (read, _) = read(None, |script| {
        script.around("inner", &[]);
        for (name, id, range, above) in [
            ("inner", 2, (0, 12), "outer"),
            ("outer", 3, (-2, 14), "group"),
        ] {
            script.runtime_id(el(name), key(id));
            let range = Span::new(name, range.0, range.1);
            script.range_of_child(el("document"), el(name), Ok(Some(el(range.name))));
            script.compared((WHOLE, START), (range, START));
            script.compared((WHOLE, END), (range, END));
            let (parent, view) = (TreeStep::Parent, Condition::Raw);
            script.walk(el(name), parent, &view, CACHE, Ok(Some(el(above))));
        }
        script.runtime_id(el("group"), key(4));
        script.range_of_child(el("document"), el("group"), Ok(None));
        script.started("inner", 50005);
        weighs(script, "line", PLAIN);
    });
    assert_eq!(read, ["<", LINE, ">Later"]);
}

/// Text of two formats is split by format, a format still mixed by word, and a
/// word still mixed by character, whose own mixed value is not said.
#[test]
fn mixed_text_is_split_by_ever_smaller_units() {
    let (read, _) = read(None, |script| {
        script.around("document", &[]);
        script.mixed(WHOLE);
        let formats = script.split(WHOLE, TextUnit::Format, &[3, 10]);
        script.run(formats[0], PLAIN);
        script.mixed(formats[1]);
        let words = script.split(formats[1], TextUnit::Word, &[8, 10]);
        script.run(words[0], BOLD);
        script.mixed(words[1]);
        let characters = script.split(words[1], TextUnit::Character, &[9, 10]);
        script.run(characters[0], PLAIN);
        script.mixed(characters[1]);
        script.text_of(characters[1]);
    });
    assert_eq!(read, ["go ", "*link ", "o", "?n"]);
}

/// A control whose own children cannot be read keeps its text, plain, and the
/// line's text goes on past it.
#[test]
fn children_that_fail_inside_a_control_leave_its_text() {
    let (read, _) = read(None, |script| {
        script.around("document", &["link"]);
        let link = Span::new("link", 3, 7);
        let within = script.child(WHOLE, (WHOLE, START), ("link", 2), link);
        assert_eq!(within.map(|within| within.name), Some(link.name));
        script.between(WHOLE, (WHOLE, START), (link, START));
        let failed = CallError::Failed(AppFailure::Unreadable);
        script.children_in_range(el(link.name), Err(failed));
        script.started("link", 50005);
        script.text_of(link);
        script.rest(WHOLE, (link, END));
    });
    assert_eq!(read[..2], ["go ", "<"]);
    assert!(
        read[2].ends_with(" link") && read[2].len() > "link".len(),
        "{read:?}"
    );
    assert_eq!(read[3..], [">", " on"]);
}

/// Children cut at the line's start and end, and an empty one between them,
/// which is answered where it is.
#[test]
fn children_are_cut_to_the_line_and_an_empty_one_kept() {
    let (read, _) = read(None, |script| {
        script.around("document", &["first", "empty", "last"]);
        let mut at = (WHOLE, START);
        for (child, range) in [
            (("first", 2), Span::new("first", -4, 3)),
            (("empty", 3), Span::new("empty", 3, 3)),
            (("last", 4), Span::new("last", 3, 14)),
        ] {
            let within = script.child(WHOLE, at, child, range).expect("a child");
            script.children_in_range(el(within.name), Ok(Vec::new()));
            script.started(child.0, 50005);
            script.run(within, PLAIN);
            at = (within, END);
        }
        script.rest(WHOLE, at);
    });
    assert_eq!(
        read,
        ["~<", "go ", ">", "<", "", ">", "<", "link on", ">Later"]
    );
}

/// Units are read until the text ends, or until half the time is gone between
/// two of them, when those read are answered.
#[test]
fn units_end_with_the_text_or_the_time() {
    let one = |script: &mut Script| {
        script.around("document", &[]);
        weighs(script, "line", PLAIN);
    };
    let (read, _) = lines((LINE, LINE), (Point::Start, 3), None, |script| {
        one(script);
        script.expand(el("start"), TextUnit::Line, Ok(el("again")));
        script.set_end(el("again"), END, el("again"), START, Ok(el("start again")));
        let next = Ok((el("next"), 0));
        script.move_by(el("start again"), TextUnit::Line, 1, next);
    });
    assert_eq!(read, [[LINE]]);
    let (read, _) = lines((LINE, LINE), (Point::Start, 3), Some(Time(100)), |script| {
        one(script);
        // The step's start and the three calls of the line's controls.
        script.now(Time(0)).now_after(4, Time(60));
    });
    assert_eq!(read, [[LINE]]);
}

/// The document is Word's.
fn word(script: &mut Script) {
    let (window, _, process) = IN_EDIT;
    script.window(window, facts("_WwG", process));
}

/// Word's text is split by format from the first, never tried whole, and a page
/// answered as the child of a table's cell is not gone into.
#[test]
fn words_text_is_split_first_and_a_page_in_a_cell_is_skipped() {
    let (read, _) = read(None, |script| {
        word(script);
        script.around("cell", &["page"]);
        script.runtime_id(el("cell"), key(2));
        let cell = Span::new("cell", 0, 10);
        script.range_of_child(el("document"), el("cell"), Ok(Some(el(cell.name))));
        script.compared((WHOLE, START), (cell, START));
        script.compared((WHOLE, END), (cell, END));
        let (parent, view) = (TreeStep::Parent, Condition::Raw);
        script.walk(el("cell"), parent, &view, CACHE, Ok(Some(el("document"))));
        script.started("cell", DATA_ITEM);
        let page = Span::new("page", 0, 10);
        script.child(WHOLE, (WHOLE, START), ("page", 3), page);
        let id = Value::Text("UIA_AutomationId_Word_Page_1".to_owned());
        script.caches("page", AUTOMATION_ID, &id);
        script.compared((WHOLE, START), (WHOLE, END));
        let rest = script.cut(WHOLE, END, (WHOLE, END));
        let formats = script.split(rest, TextUnit::Format, &[10]);
        script.run(formats[0], PLAIN);
    });
    assert_eq!(read, ["<", LINE, ">"]);
}

/// An empty cell of Word's, whose text is its end mark alone, is read from its
/// start, which alone is answered as in the cell; so the mark is no text of it.
#[test]
fn an_empty_cell_of_words_is_read_from_its_start() {
    let (read, _) = lines(("\u{7}", ""), (Point::Start, 1), None, |script| {
        word(script);
        script.enclosing_element(el("start"), CACHE, Ok(Some(el("document"))));
        script.children_in_range(el("start"), Ok(Vec::new()));
        script.set_end(el("start"), END, el("start"), START, Ok(el("at")));
        script.move_by(el("at"), TextUnit::Format, 1, Ok((el("stuck"), 0)));
        weighs(script, "start", PLAIN);
        script.text(el("start"), most(MAX_CHUNK_BYTES + 1), Ok(Vec::new()));
    });
    assert_eq!(read, [[""]]);
}
