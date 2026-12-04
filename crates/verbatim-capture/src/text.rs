//! What is read of the focused element's text: its caret and selection as
//! often as they are asked for, and where its units and formats begin when
//! the text changed.

use std::collections::BTreeMap;

use verbatim_world::format::{
    Boundaries, Caret, ElementId, Embedded, Line, Link, List, Run, Span, TextEnd, TextLine,
    TextModel, Unit, Value, WorldTime,
};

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

    /// The whole text.
    fn document(&mut self) -> Option<Self::Range>;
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
    /// From where `range` ends, `count` units on, with how many there were.
    fn next(&mut self, range: &Self::Range, unit: Unit, count: i32) -> Option<(Self::Range, i32)>;
    /// The last place an insertion point can be.
    fn last(&mut self, document: &Self::Range) -> Option<Self::Range>;
    /// Every attribute over a range.
    fn attributes(&mut self, range: &Self::Range) -> Option<BTreeMap<String, Value>>;
    /// The elements embedded in a range, with the text each covers.
    fn embedded(&mut self, range: &Self::Range) -> Option<Vec<(ElementId, Self::Range)>>;
    /// The time.
    fn now(&self) -> WorldTime;
}

/// What was last read of the focused element's text.
#[derive(Debug)]
pub struct Sampled<R> {
    line: Option<TextLine>,
    glimpse: Option<Glimpse<R>>,
}

/// What shows that a text or its selection changed, in few calls and
/// without the whole text, which a terminal's history makes long.
#[derive(Debug)]
struct Glimpse<R> {
    visible: Vec<String>,
    selection: Vec<R>,
}

impl<R> Default for Sampled<R> {
    fn default() -> Self {
        Self {
            line: None,
            glimpse: None,
        }
    }
}

impl<R: Clone> Sampled<R> {
    /// Reads the text of `element` after an event at `t0`, or now for none.
    /// `changed` is whether that event says the text or its format changed.
    /// Answers its line when the world does not say it yet. A text that
    /// changed while it was read is written without its units, and the next
    /// read has them.
    pub fn read<P: Provider<Range = R>>(
        &mut self,
        provider: &mut P,
        element: &ElementId,
        t0: Option<WorldTime>,
        changed: bool,
    ) -> Option<Line> {
        let event = t0.is_some();
        let t0 = t0.unwrap_or_else(|| provider.now());
        let last = self.line.take().filter(|last| last.element == *element);
        let before = self.glimpse.take();
        let glimpse = glimpse(provider)?;
        if !event
            && let (Some(last), Some(before)) = (&last, before)
            && same(provider, &before, &glimpse)
        {
            self.line = Some(last.clone());
            self.glimpse = Some(before);
            return None;
        }
        let document = provider.document()?;
        let content = provider.text(&document)?;
        let wide: Vec<u16> = content.encode_utf16().collect();
        let mut asked = Asked {
            provider,
            document,
            length: length(&content),
        };
        let selection = asked.selection()?;
        let same_text = last.as_ref().is_some_and(|last| last.content == content);
        let same = same_text && !changed;
        if same
            && last
                .as_ref()
                .is_some_and(|last| last.selection == selection)
        {
            self.line = last;
            self.glimpse = Some(glimpse);
            return None;
        }
        let mut line = TextLine {
            t0,
            t1: t0,
            element: element.clone(),
            model: TextModel::Uia,
            content,
            runs: Vec::new(),
            caret: asked.caret()?,
            visible: asked.visible()?,
            selection,
            boundaries: BTreeMap::new(),
            end: TextEnd::Reachable,
            embedded: List {
                complete: false,
                items: Vec::new(),
            },
        };
        let part = asked.part(&line.visible);
        let last = last.filter(|last| same && !last.boundaries.is_empty());
        let mut glimpse = Some(glimpse);
        if let Some(last) = last.filter(|last| asked.part(&last.visible) == part) {
            line.runs = last.runs;
            line.boundaries = last.boundaries;
            line.end = last.end;
            line.embedded = last.embedded;
        } else {
            let units = asked.units(&wide, part);
            // What the text was before the units were read is what the
            // offsets are into.
            let still = asked.provider.document();
            let still = still.and_then(|document| asked.provider.text(&document));
            if still.as_ref() != Some(&line.content) {
                glimpse = None;
            } else if let Some((runs, boundaries, end, embedded)) = units {
                line.runs = runs;
                line.boundaries = boundaries;
                line.end = end;
                line.embedded = embedded;
            }
        }
        line.t1 = asked.provider.now().max(t0);
        self.line = Some(line.clone());
        self.glimpse = glimpse;
        Some(Line::Text(Box::new(line)))
    }
}

fn glimpse<P: Provider>(provider: &mut P) -> Option<Glimpse<P::Range>> {
    let visible = provider.visible()?;
    let visible = visible.iter().map(|range| provider.text(range));
    Some(Glimpse {
        visible: visible.collect::<Option<_>>()?,
        selection: provider.selection()?,
    })
}

fn same<P: Provider>(provider: &mut P, one: &Glimpse<P::Range>, other: &Glimpse<P::Range>) -> bool {
    let mut pairs = one.selection.iter().zip(&other.selection);
    one.visible == other.visible
        && one.selection.len() == other.selection.len()
        && pairs.all(|(one, other)| provider.same(one, other))
}

/// What a text's units are: its formats, where each unit begins, its end's
/// rule, and the elements in it.
type Units = (
    Vec<Run>,
    BTreeMap<Unit, Boundaries>,
    TextEnd,
    List<Embedded>,
);

/// One text being read.
struct Asked<'a, P: Provider> {
    provider: &'a mut P,
    document: P::Range,
    length: u32,
}

impl<P: Provider> Asked<'_, P> {
    /// How far into the text a range is; none when the text changed under
    /// the read.
    fn span(&mut self, range: &P::Range) -> Option<Span> {
        let before = self.provider.before(&self.document, range)?;
        let start = length(&self.provider.text(&before)?);
        let end = start + length(&self.provider.text(range)?);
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

    fn units(&mut self, content: &[u16], part: Span) -> Option<Units> {
        let visible = self.provider.visible()?;
        let from = match visible.first() {
            Some(first) if part.0 > 0 => first.clone(),
            _ => self.document.clone(),
        };
        if self.span(&from)?.0 != part.0 {
            return None;
        }
        let from = self.provider.start(&from)?;
        let mut boundaries = BTreeMap::from([(Unit::Document, Boundaries::Whole)]);
        boundaries.insert(Unit::Character, self.characters(content, &from, part)?);
        for unit in WALKED {
            boundaries.insert(unit, self.starts(&from, part, unit)?);
        }
        let (formats, end) = self.walk(&from, part, Unit::Format, |provider, range| {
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
        if part != Span(0, self.length) {
            let embedded = List {
                complete: false,
                items: Vec::new(),
            };
            return Some((runs.collect(), boundaries, end, embedded));
        }
        let document = self.document.clone();
        let embedded = self.provider.embedded(&document)?;
        let embedded = embedded.into_iter().map(|(element, range)| {
            let span = self.span(&range)?;
            Some(Embedded { element, span })
        });
        let embedded = List {
            complete: true,
            items: embedded.collect::<Option<_>>()?,
        };
        Some((runs.collect(), boundaries, end, embedded))
    }

    /// Where the characters begin. When the part has as many as it has code
    /// points, each is one, since no character is less.
    fn characters(&mut self, content: &[u16], from: &P::Range, part: Span) -> Option<Boundaries> {
        let text = content.get(part.0 as usize..part.1 as usize)?;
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
            at += u32::from(character.len_utf16() == 2) + 1;
            start
        });
        Some(Boundaries::Part {
            span: part,
            starts: starts.collect(),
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
            at += text;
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
mod tests;
