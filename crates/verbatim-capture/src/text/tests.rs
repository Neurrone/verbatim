//! Text read of a provider held here: the world must answer as it does.

use verbatim_world::{Range, Server, SimTime};

use super::*;
use crate::testing::{Time, world};

/// A text whose words end after their spaces, its lines after `\n`.
#[derive(Clone)]
pub(crate) struct Fake {
    text: Vec<u16>,
    pub caret: u32,
    visible: Span,
    pub time: Time,
    /// How many calls there were.
    calls: usize,
    /// What the text becomes at this many calls more.
    changes: Option<(usize, &'static str)>,
}

pub(crate) fn fake(text: &str) -> Fake {
    let text: Vec<u16> = text.encode_utf16().collect();
    Fake {
        visible: Span(0, u32::try_from(text.len()).expect("a short text")),
        text,
        caret: 0,
        time: Time::at(1000),
        calls: 0,
        changes: None,
    }
}

impl Fake {
    fn called(&mut self) {
        self.calls += 1;
        self.time.tick();
        if let Some((after, text)) = self.changes
            && self.calls == after
        {
            self.text = text.encode_utf16().collect();
        }
    }

    fn length(&self) -> u32 {
        u32::try_from(self.text.len()).expect("a short text")
    }

    /// Where the unit that starts at `at` ends.
    fn unit_end(&self, at: u32, unit: Unit) -> u32 {
        let last = match unit {
            Unit::Word => ' ',
            Unit::Line | Unit::Paragraph => '\n',
            Unit::Character => return at + 1 + u32::from(self.text[at as usize] == 0xD83D),
            Unit::Format | Unit::Page | Unit::Document => return self.length(),
        };
        let rest = &self.text[at as usize..];
        let end = rest.iter().position(|one| *one == last as u16);
        end.map_or(self.length(), |end| {
            at + u32::try_from(end).expect("a short text") + 1
        })
    }
}

impl Provider for Fake {
    type Range = Span;
    type Node = &'static str;

    fn document(&mut self) -> Option<Span> {
        self.called();
        Some(Span(0, self.length()))
    }

    fn selects(&mut self) -> Option<i32> {
        Some(1)
    }

    fn selection(&mut self) -> Option<Vec<Span>> {
        self.called();
        Some(vec![Span(self.caret, self.caret)])
    }

    fn visible(&mut self) -> Option<Vec<Span>> {
        self.called();
        Some(vec![self.visible])
    }

    fn caret(&mut self) -> Option<Option<(Span, bool)>> {
        self.called();
        Some(Some((Span(self.caret, self.caret), true)))
    }

    fn text(&mut self, range: &Span) -> Option<String> {
        self.called();
        let end = range.1.min(self.length());
        String::from_utf16(&self.text[range.0.min(end) as usize..end as usize]).ok()
    }

    fn same(&mut self, one: &Span, other: &Span) -> bool {
        self.called();
        one == other
    }

    fn before(&mut self, document: &Span, range: &Span) -> Option<Span> {
        Some(Span(document.0, range.0))
    }

    fn start(&mut self, range: &Span) -> Option<Span> {
        Some(Span(range.0, range.0))
    }

    fn enclosing(&mut self, range: &Span, unit: Unit) -> Option<Span> {
        self.called();
        let mut start = 0;
        loop {
            let end = self.unit_end(start, unit);
            if range.0 < end {
                return Some(Span(start, end));
            }
            start = end;
        }
    }

    fn next(&mut self, range: &Span, unit: Unit, count: i32) -> Option<(Span, i32)> {
        self.called();
        let (mut end, mut moved) = (range.1, 0);
        while moved < count && end < self.length() {
            end = self.unit_end(end, unit);
            moved += 1;
        }
        Some((Span(range.1, end), moved))
    }

    fn last(&mut self, _: &Span) -> Option<Span> {
        Some(Span(self.length(), self.length()))
    }

    fn attributes(&mut self, _: &Span) -> Option<BTreeMap<String, Value>> {
        self.called();
        Some(BTreeMap::from([("FontWeight".to_owned(), Value::I4(400))]))
    }

    fn embedded(&mut self, _: &Span) -> Option<Vec<Inside<Self>>> {
        let link = ElementId("link".to_owned());
        Some(vec![(link, "link", Span(0, 3))])
    }

    fn now(&self) -> WorldTime {
        self.time.now()
    }
}

fn id() -> ElementId {
    ElementId("box".to_owned())
}

/// A server over the box, which holds these texts.
fn server(lines: Vec<Line>) -> Server {
    let element = |id, parent: serde_json::Value, children: &[&str]| -> Line {
        let element = serde_json::json!({"element": {"t0": 0, "t1": 0, "id": id,
            "runtime_id": [1], "view": {"control": true, "content": true},
            "raw_parent": parent, "raw_children": {"complete": true, "items": children},
            "patterns": {}, "props": {}}});
        serde_json::from_value(element).expect("a line")
    };
    let mut lines = lines;
    lines.push(element("box", "none".into(), &["link"]));
    lines.push(element("link", serde_json::json!({"is": "box"}), &[]));
    Server::new(world(&BTreeMap::new(), &lines))
}

fn line(read: Option<Read<Fake>>) -> TextLine {
    match read {
        Some((Line::Text(line), _)) => *line,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_world_moves_by_the_providers_units() {
    let mut fake = fake("one two\nred 😀");
    fake.caret = 4;
    let read = Sampled::default().read(&mut fake, &id(), Some(WorldTime(5)), None);
    let mut server = server(vec![read.expect("a line").0]);
    let now = SimTime(5);
    let document = server.document_range(now, id()).expect("a text");
    let at = |start, end| Range {
        span: Span(start, end),
        ..document.clone()
    };
    for unit in [Unit::Character, Unit::Word, Unit::Line, Unit::Paragraph] {
        let mut start = 0;
        while start < fake.length() {
            let end = fake.unit_end(start, unit);
            let expanded = server.expand(now, at(start, start), unit);
            assert_eq!(expanded.expect("a unit").span, Span(start, end));
            start = end;
        }
    }
    let selection = server.selection(now, id()).expect("a selection");
    assert_eq!(selection, [at(4, 4)]);
    let weight = server.attribute(now, at(0, 12), "FontWeight".to_owned());
    assert_eq!(weight, Ok(Value::I4(400)));
    let link = server.range_children(now, at(0, 12));
    assert_eq!(link, Ok(vec![ElementId("link".to_owned())]));
    assert_eq!(server.misses(), []);
}

#[test]
fn a_moved_caret_costs_no_second_read_of_the_units() {
    let mut fake = fake("one two\nred");
    let mut sampled = Sampled::default();
    let first = line(sampled.read(&mut fake, &id(), None, None));
    let before = fake.calls;
    assert!(sampled.read(&mut fake, &id(), None, None).is_none());
    assert_eq!(fake.calls - before, 7);
    fake.caret = 3;
    fake.time.0.set(2000);
    let before = fake.calls;
    let second = line(sampled.read(&mut fake, &id(), None, None));
    assert_eq!(second.selection.items, [Span(3, 3)]);
    assert_eq!(second.boundaries, first.boundaries);
    assert_eq!(second.t0, WorldTime(2000));
    assert_eq!(fake.calls - before, 19);
    // A change of format comes with no change of the text. What it found is
    // what the world has.
    let before = fake.calls;
    let t = Some(WorldTime(3000));
    assert!(sampled.read(&mut fake, &id(), t, t).is_none());
    assert_eq!(fake.calls - before, 43);
}

#[test]
fn a_text_that_changes_under_its_read_has_its_units_at_the_next() {
    let mut fake = fake("one two");
    fake.changes = Some((20, "three"));
    let mut sampled = Sampled::default();
    let torn = line(sampled.read(&mut fake, &id(), None, None));
    assert_eq!(
        (torn.content.as_str(), torn.boundaries.len()),
        ("one two", 0)
    );
    let whole = line(sampled.read(&mut fake, &id(), None, None));
    assert_eq!(
        (whole.content.as_str(), whole.boundaries.len()),
        ("three", 5)
    );
}

#[test]
fn a_long_text_has_its_units_where_it_is_visible() {
    let row = "0123456 89\n";
    let mut fake = fake(&row.repeat(1000));
    fake.visible = Span(10_967, 11_000);
    fake.caret = 11_000;
    let read = Sampled::default().read(&mut fake, &id(), Some(WorldTime(5)), None);
    let mut server = server(vec![read.expect("a line").0]);
    let now = SimTime(5);
    let visible = server.visible_ranges(now, id()).expect("a visible range");
    let mut expanded = |unit| {
        let mut first = visible[0].clone();
        first.span.1 = first.span.0;
        let range = server.expand(now, first, unit);
        range.map(|range| range.span)
    };
    assert_eq!(expanded(Unit::Character), Ok(Span(10_967, 10_968)));
    let word = server.move_range(now, visible[0].clone(), Unit::Word, 1);
    assert_eq!(word.expect("a word").range.span, Span(10_975, 10_986));
}
