//! What is read of an element's text: its caret and selection as
//! often as they are asked for, and where its units and formats begin when
//! the text changed.

use std::collections::BTreeMap;

use verbatim_world::format::{
    Boundaries, Caret, ElementId, Embedded, Line, Link, List, Run, Span, TextEnd, TextLine,
    TextModel, Unit, Value, WorldTime,
};

use crate::said::Said;

/// The longest text whose units are read whole, in UTF-16 units. A longer
/// one, such as a terminal's with its history, has them read where it is
/// visible.
const WHOLE: u32 = 2000;

/// The units whose starts are read one by one.
const WALKED: [Unit; 3] = [Unit::Word, Unit::Line, Unit::Paragraph];

/// An element's text, by one provider. Each method is a few calls into the
/// application, `None` when one of them failed.
pub trait Provider {
    /// A range of the text.
    type Range: Clone;
    /// What an element is read by.
    type Node;

    /// The whole text.
    fn document(&mut self) -> Option<Self::Range>;
    /// What can be selected, by UI Automation's number.
    fn selects(&mut self) -> Option<i32>;
    /// The selected ranges.
    fn selection(&mut self) -> Option<Vec<Self::Range>>;
    /// The visible ranges.
    fn visible(&mut self) -> Option<Vec<Self::Range>>;
    /// The caret, with whether the text has the focus; none where the
    /// provider gives none.
    fn caret(&mut self) -> Option<Option<(Self::Range, bool)>>;
    /// A range's text.
    fn text(&mut self, range: &Self::Range) -> Option<String>;
    /// Whether two ranges are one.
    fn same(&mut self, one: &Self::Range, other: &Self::Range) -> bool;
    /// `document` up to where `range` starts.
    fn before(&mut self, document: &Self::Range, range: &Self::Range) -> Option<Self::Range>;
    /// An insertion point where `range` starts.
    fn start(&mut self, range: &Self::Range) -> Option<Self::Range>;
    /// The `unit` that `range` starts in.
    fn enclosing(&mut self, range: &Self::Range, unit: Unit) -> Option<Self::Range>;
    /// From where `range` ends, `count` units on, with how many there were.
    fn next(&mut self, range: &Self::Range, unit: Unit, count: i32) -> Option<(Self::Range, i32)>;
    /// The last place an insertion point can be.
    fn last(&mut self, document: &Self::Range) -> Option<Self::Range>;
    /// Every attribute over a range.
    fn attributes(&mut self, range: &Self::Range) -> Option<BTreeMap<String, Value>>;
    /// The elements embedded in a range, with the text each covers; none
    /// when there are too many to ask each.
    fn embedded(&mut self, range: &Self::Range) -> Option<Vec<Inside<Self>>>;
    /// The time.
    fn now(&self) -> WorldTime;
}

/// An element embedded in a text.
pub type Inside<P> = (ElementId, <P as Provider>::Node, <P as Provider>::Range);

/// A text's line, with the elements embedded in it.
pub type Read<P> = (Line, Vec<(ElementId, <P as Provider>::Node)>);

/// What was last read of one element's text.
pub struct Sampled<P: Provider> {
    said: Said<(), TextLine>,
    /// The text as last looked at, and when reading its units began.
    last: Option<(Glimpse<P::Range>, WorldTime)>,
}

/// What shows that a text or its selection changed, in few calls and
/// without the whole text, which a terminal's history makes long.
struct Glimpse<R> {
    visible: Vec<String>,
    /// The visible ranges, the selected ones and the caret's.
    places: Vec<R>,
    /// Whether the text has the focus, where there is a caret.
    active: Option<bool>,
}

impl<P: Provider> Default for Sampled<P> {
    fn default() -> Self {
        Self {
            said: Said::default(),
            last: None,
        }
    }
}

impl<P: Provider> Sampled<P> {
    /// Reads the text of `element` after an event at `t0`, or now for none.
    /// `changed` is when the last event arrived that says the text or its
    /// format changed. Answers its line when the world does not say it yet,
    /// with the elements in it. Of a text that changed while it was read,
    /// only what one call read is written, and the next read has the rest.
    pub fn read(
        &mut self,
        provider: &mut P,
        element: &ElementId,
        t0: Option<WorldTime>,
        changed: Option<WorldTime>,
    ) -> Option<Read<P>> {
        let began = provider.now();
        let t0 = t0.unwrap_or(began);
        let last = self.last.take();
        let glimpse = glimpse(provider)?;
        // What was read after the change arrived has it.
        let last = last.filter(|last| changed.is_none_or(|changed| changed <= last.1));
        let known = self.said.last(&()).filter(|_| last.is_some()).cloned();
        if let (Some((before, walked)), Some(line)) = (&last, &known)
            && same(provider, before, &glimpse)
        {
            let line = line.clone();
            self.last = Some((glimpse, *walked));
            return self.news(provider, line, t0).map(|line| (line, Vec::new()));
        }
        let document = provider.document()?;
        let content = provider.text(&document)?;
        let mut asked = Asked {
            provider,
            document,
            length: length(&content),
        };
        let mut line = TextLine {
            t0,
            t1: t0,
            element: element.clone(),
            model: TextModel::Uia,
            selects: None,
            runs: Vec::new(),
            selection: asked.selection().unwrap_or_else(unread),
            caret: asked.caret().unwrap_or(Link::Unrecorded),
            visible: asked.visible().unwrap_or_else(unread),
            boundaries: BTreeMap::new(),
            end: TextEnd::Reachable,
            embedded: unread(),
            content,
        };
        line.selects = asked.provider.selects();
        let mut inside = Vec::new();
        let mut whole = asked.still(&line.content);
        if whole {
            let part = asked.part(&line.visible);
            let same = known.filter(|known| {
                known.content == line.content
                    && !known.boundaries.is_empty()
                    && asked.part(&known.visible) == part
            });
            let mut walked = last.map_or(began, |last| last.1);
            if let Some(known) = same {
                line.runs = known.runs;
                line.boundaries = known.boundaries;
                line.end = known.end;
                line.embedded = known.embedded;
            } else {
                walked = began;
                let units = asked.units(&line.content, part);
                whole = asked.still(&line.content);
                if whole && let Some(units) = units {
                    line.runs = units.runs;
                    line.boundaries = units.boundaries;
                    line.end = units.end;
                    if let Some(embedded) = units.embedded {
                        let items = embedded.iter().map(|(one, _)| one.clone()).collect();
                        line.embedded = List {
                            complete: true,
                            items,
                        };
                        let inner = embedded.into_iter();
                        inside = inner.map(|(one, node)| (one.element, node)).collect();
                    }
                }
            }
            if whole {
                self.last = Some((glimpse, walked));
            }
        } else {
            // The offsets are into what the text became.
            line.selection = unread();
            line.caret = Link::Unrecorded;
            line.visible = unread();
        }
        let line = self.news(provider, line, t0)?;
        Some((line, inside))
    }

    /// The line that a read begun at `t0` found, when it is to be written.
    fn news(&mut self, provider: &P, line: TextLine, t0: WorldTime) -> Option<Line> {
        // Its own times are no news.
        let none = WorldTime(0);
        let fact = TextLine {
            t0: none,
            t1: none,
            ..line
        };
        let t1 = provider.now();
        self.said
            .news((), t0, fact.clone())
            .then(|| Line::Text(Box::new(TextLine { t0, t1, ..fact })))
    }
}

/// A list that was not read whole.
fn unread<T>() -> List<T> {
    List {
        complete: false,
        items: Vec::new(),
    }
}

fn glimpse<P: Provider>(provider: &mut P) -> Option<Glimpse<P::Range>> {
    let mut places = provider.visible()?;
    let visible = places.iter().map(|range| provider.text(range));
    let visible = visible.collect::<Option<_>>()?;
    places.extend(provider.selection()?);
    let (caret, active) = provider.caret()?.unzip();
    places.extend(caret);
    Some(Glimpse {
        visible,
        places,
        active,
    })
}

fn same<P: Provider>(provider: &mut P, one: &Glimpse<P::Range>, other: &Glimpse<P::Range>) -> bool {
    let mut pairs = one.places.iter().zip(&other.places);
    (&one.visible, one.active) == (&other.visible, other.active)
        && one.places.len() == other.places.len()
        && pairs.all(|(one, other)| provider.same(one, other))
}

/// What a text's units are.
struct Units<N> {
    runs: Vec<Run>,
    boundaries: BTreeMap<Unit, Boundaries>,
    end: TextEnd,
    /// The elements in it, none when they could not all be read.
    embedded: Option<Vec<(Embedded, N)>>,
}

/// One text being read.
struct Asked<'a, P: Provider> {
    provider: &'a mut P,
    document: P::Range,
    length: u32,
}

impl<P: Provider> Asked<'_, P> {
    /// Whether the text is still what was read, so that what was read since
    /// is of the same text.
    fn still(&mut self, content: &str) -> bool {
        let document = self.provider.document();
        let text = document.and_then(|document| self.provider.text(&document));
        text.as_deref() == Some(content)
    }

    /// How far into the text a range is; none when the text changed under
    /// the read.
    fn span(&mut self, range: &P::Range) -> Option<Span> {
        let before = self.provider.before(&self.document, range)?;
        let start = length(&self.provider.text(&before)?);
        let end = start.checked_add(length(&self.provider.text(range)?))?;
        (end <= self.length).then_some(Span(start, end))
    }

    fn spans(&mut self, ranges: &[P::Range]) -> Option<List<Span>> {
        let spans = ranges.iter().map(|range| self.span(range));
        Some(List {
            complete: true,
            items: spans.collect::<Option<_>>()?,
        })
    }

    fn selection(&mut self) -> Option<List<Span>> {
        let ranges = self.provider.selection()?;
        self.spans(&ranges)
    }

    fn visible(&mut self) -> Option<List<Span>> {
        let ranges = self.provider.visible()?;
        self.spans(&ranges)
    }

    fn caret(&mut self) -> Option<Link<Caret>> {
        Some(match self.provider.caret()? {
            None => Link::None,
            Some((range, active)) => Link::Is(Caret {
                at: self.span(&range)?.0,
                active,
            }),
        })
    }

    /// The part of the text whose units are read.
    fn part(&self, visible: &List<Span>) -> Span {
        if self.length <= WHOLE {
            return Span(0, self.length);
        }
        let start = visible.items.iter().map(|span| span.0).min();
        let end = visible.items.iter().map(|span| span.1).max();
        Span(start.unwrap_or(0), end.unwrap_or(0))
    }

    fn units(&mut self, content: &str, part: Span) -> Option<Units<P::Node>> {
        let visible = self.provider.visible()?;
        let from = match visible.first() {
            Some(first) if part.0 > 0 => first.clone(),
            _ => self.document.clone(),
        };
        if self.span(&from)?.0 != part.0 {
            return None;
        }
        let from = self.provider.start(&from)?;
        let content: Vec<u16> = content.encode_utf16().collect();
        let mut boundaries = BTreeMap::from([(Unit::Document, Boundaries::Whole)]);
        boundaries.insert(Unit::Character, self.characters(&content, &from, part)?);
        for unit in WALKED {
            let (from, part) = self.first(&from, part, unit)?;
            boundaries.insert(unit, self.starts(&from, part, unit)?);
        }
        let (from, formatted) = self.first(&from, part, Unit::Format)?;
        let (formats, end) = self.walk(&from, formatted, Unit::Format, |provider, range| {
            provider.attributes(range)
        })?;
        let ends = formats.iter().skip(1).map(|format| format.0);
        let ends: Vec<u32> = ends.chain([end]).collect();
        let runs = formats.into_iter().zip(ends);
        let runs = runs.map(|((start, attributes), end)| Run {
            span: Span(start, end),
            attributes,
        });
        let last = self.provider.last(&self.document)?;
        let end = if self.span(&last)?.0 == self.length {
            TextEnd::Reachable
        } else {
            TextEnd::FinalMark
        };
        Some(Units {
            runs: runs.collect(),
            boundaries,
            end,
            embedded: self.embedded(),
        })
    }

    fn embedded(&mut self) -> Option<Vec<(Embedded, P::Node)>> {
        let document = self.document.clone();
        let embedded = self.provider.embedded(&document)?;
        let embedded = embedded.into_iter().map(|(element, node, range)| {
            let span = self.span(&range)?;
            Some((Embedded { element, span }, node))
        });
        embedded.collect()
    }

    /// Where the `unit` that the part starts in does, with the part from
    /// there: a visible part can start inside a paragraph.
    fn first(&mut self, from: &P::Range, part: Span, unit: Unit) -> Option<(P::Range, Span)> {
        if part.0 == 0 {
            return Some((from.clone(), part));
        }
        let first = self.provider.enclosing(from, unit)?;
        let before = self.provider.before(&first, from)?;
        let start = part.0.checked_sub(length(&self.provider.text(&before)?))?;
        Some((self.provider.start(&first)?, Span(start, part.1)))
    }

    /// Where the characters begin. When the part has as many as it has code
    /// points, each is one, since no character is less.
    fn characters(&mut self, content: &[u16], from: &P::Range, part: Span) -> Option<Boundaries> {
        let text = content.get(crate::widths::count(part.0)..crate::widths::count(part.1))?;
        let text = String::from_utf16(text).ok()?;
        let count = i32::try_from(text.chars().count()).ok()?;
        let (all, moved) = self.provider.next(from, Unit::Character, count)?;
        if moved != count || self.provider.text(&all)? != text {
            return self.starts(from, part, Unit::Character);
        }
        if part == Span(0, self.length) {
            return Some(Boundaries::CodePoints);
        }
        let mut at = part.0;
        let starts = text.chars().map(|character| {
            let start = at;
            at = at.checked_add(u32::try_from(character.len_utf16()).ok()?)?;
            Some(start)
        });
        Some(Boundaries::Part {
            span: part,
            starts: starts.collect::<Option<_>>()?,
        })
    }

    fn starts(&mut self, from: &P::Range, part: Span, unit: Unit) -> Option<Boundaries> {
        let (starts, end) = self.walk(from, part, unit, |_, _| Some(()))?;
        let starts = starts.into_iter().map(|start| start.0).collect();
        Some(if (part.0, end) == (0, self.length) {
            Boundaries::Starts(starts)
        } else {
            let span = Span(part.0, end);
            Boundaries::Part { span, starts }
        })
    }

    /// Each `unit` in the part, with what `of` reads of it, and where the
    /// last one ends.
    fn walk<R>(
        &mut self,
        from: &P::Range,
        part: Span,
        unit: Unit,
        of: impl Fn(&mut P, &P::Range) -> Option<R>,
    ) -> Option<(Vec<(u32, R)>, u32)> {
        let mut found = Vec::new();
        let (mut at, mut range) = (part.0, from.clone());
        while at < part.1 {
            let (next, moved) = self.provider.next(&range, unit, 1)?;
            let text = length(&self.provider.text(&next)?);
            // A provider that has no more, or whose unit is empty, ends it
            // short of the text's end.
            if moved == 0 || text == 0 {
                break;
            }
            found.push((at, of(self.provider, &next)?));
            at = at.checked_add(text)?;
            range = next;
        }
        (at <= self.length).then_some((found, at))
    }
}

/// A text's length in UTF-16 units.
fn length(text: &str) -> u32 {
    u32::try_from(text.encode_utf16().count()).unwrap_or(u32::MAX)
}

#[cfg(test)]
pub(crate) mod tests;
