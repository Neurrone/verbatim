//! A recorded text, and UI Automation's range rules over it, from
//! Microsoft's documentation of `IUIAutomationTextRange`. Where the
//! recording's provider decides, the recording says.

use serde::{Deserialize, Serialize};

use crate::format::{Boundaries, ElementId, Link, Span, TextEnd, TextLine, Unit, Value};
use crate::reads::Why;
use crate::world::ReadTimes;

/// A range a reader holds: offsets into its element's text as it was when
/// the range was made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Range {
    /// The text's element.
    pub element: ElementId,
    /// The recorder's read of the text the offsets are into.
    pub text: ReadTimes,
    /// The text it spans.
    pub span: Span,
}

/// One end of a range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Endpoint {
    /// Its start.
    Start,
    /// Its end.
    End,
}

/// A range after a move.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Moved {
    /// Where it is now.
    pub range: Range,
    /// How many units it moved, negative for backwards.
    pub moved: i32,
}

impl Span {
    pub(crate) fn end_of(self, endpoint: Endpoint) -> u32 {
        match endpoint {
            Endpoint::Start => self.0,
            Endpoint::End => self.1,
        }
    }

    /// The span with one end moved, taking the other along when they cross.
    pub(crate) fn with(self, endpoint: Endpoint, to: u32) -> Self {
        match endpoint {
            Endpoint::Start => Self(to, self.1.max(to)),
            Endpoint::End => Self(self.0.min(to), to),
        }
    }
}

/// One recorded text.
#[derive(Debug)]
pub(crate) struct Text {
    units: Vec<u16>,
    length: u32,
    pub(crate) line: TextLine,
}

impl Text {
    pub(crate) fn parse(line: TextLine) -> Result<Self, String> {
        let units: Vec<u16> = line.content.encode_utf16().collect();
        let length = u32::try_from(units.len()).map_err(|error| error.to_string())?;
        let caret = match line.caret {
            Link::Is(caret) => Some(Span(caret.at, caret.at)),
            Link::None | Link::Gone | Link::Unrecorded => None,
        };
        let spans = (line.selection.items.iter())
            .chain(&line.visible.items)
            .chain(line.runs.iter().map(|run| &run.span))
            .chain(line.embedded.items.iter().map(|embedded| &embedded.span))
            .chain(&caret);
        for span in spans {
            if span.0 > span.1 || span.1 > length {
                return Err(format!("{span:?} is not in a text of length {length}"));
            }
        }
        let runs = line.runs.iter();
        if runs
            .clone()
            .zip(runs.skip(1))
            .any(|(one, next)| one.span.1 > next.span.0)
        {
            return Err("its runs overlap".to_owned());
        }
        for (unit, boundaries) in &line.boundaries {
            let (part, starts) = match boundaries {
                Boundaries::CodePoints | Boundaries::Whole => continue,
                Boundaries::Starts(starts) => (Span(0, length), starts),
                Boundaries::Part { span, starts } => (*span, starts),
            };
            let first = (part.0 < part.1).then_some(&part.0);
            let rising = starts
                .iter()
                .zip(starts.iter().skip(1))
                .all(|(one, next)| one < next);
            let inside = starts.last().is_none_or(|last| *last < part.1);
            let in_text = part.0 <= part.1 && part.1 <= length;
            if starts.first() != first || !rising || !inside || !in_text {
                return Err(format!(
                    "its {unit:?} starts are not in order from {}",
                    part.0
                ));
            }
        }
        Ok(Self {
            units,
            length,
            line,
        })
    }

    pub(crate) fn length(&self) -> u32 {
        self.length
    }

    /// The units in `span`, `None` where it is not inside the text.
    fn slice(&self, span: Span) -> Option<&[u16]> {
        let from = usize::try_from(span.0).ok()?;
        let to = usize::try_from(span.1).ok()?;
        self.units.get(from..to)
    }

    /// The units in `span`, a span the world issued on this text.
    #[expect(
        clippy::panic,
        reason = "a span the world issued that is not inside its text is a bug of the world's, \
                  which fails the replay loudly rather than reach the reader as an answer"
    )]
    fn issued(&self, span: Span) -> &[u16] {
        let Some(units) = self.slice(span) else {
            panic!(
                "the world issued {span:?}, outside a text of length {}",
                self.length
            );
        };
        units
    }

    /// The text in `span`, at most `most` UTF-16 units of it. The span is one
    /// the world issued, and [`Text::keeps`] found it inside this text.
    #[expect(
        clippy::map_err_ignore,
        reason = "UTF-16 that does not decode says only that it holds a lone surrogate, which \
                  a span that splits a character, or a recorded text with one, leaves"
    )]
    pub(crate) fn text(&self, span: Span, most: Option<u32>) -> Result<String, Why> {
        let end = most.map_or(span.1, |most| span.1.min(span.0.saturating_add(most)));
        String::from_utf16(self.issued(Span(span.0, end))).map_err(|_| Why::SplitsCharacter)
    }

    /// Whether `span`, issued on `old`, holds the same place here: every
    /// provider agrees only where no text up to its end changed. A text now
    /// shorter than the span's end does not.
    pub(crate) fn keeps(&self, span: Span, old: &Self) -> bool {
        let before = Span(0, span.1);
        let then = old.issued(before);
        self.slice(before).is_some_and(|here| here == then)
    }

    /// Where `unit` begins and ends.
    fn units(&self, unit: Unit) -> Result<Units, Why> {
        let mut part = Span(0, self.length());
        let starts = match self.line.boundaries.get(&unit) {
            None => return Err(Why::UnitNotRecorded),
            Some(Boundaries::Starts(starts)) => starts.clone(),
            Some(Boundaries::Part { span, starts }) => {
                part = *span;
                starts.clone()
            }
            Some(Boundaries::Whole) => (0..self.length().min(1)).collect(),
            Some(Boundaries::CodePoints) => (0..)
                .zip(&self.units)
                .filter(|(_, unit)| !(0xDC00..=0xDFFF).contains(*unit))
                .map(|(start, _)| start)
                .collect(),
        };
        Ok(Units {
            starts,
            part,
            length: self.length(),
        })
    }

    pub(crate) fn expand(&self, span: Span, unit: Unit) -> Result<Span, Why> {
        let units = self.units(unit)?;
        let one = units.at(span.0)?;
        let exact = span.0 == one.0
            && span.1 > one.1
            && (span.1 == self.length() || units.starts.contains(&span.1));
        // The documentation leaves an exact number of units as it is, and
        // calls the method shortening: providers differ.
        if exact {
            return Err(Why::ProviderDecides);
        }
        Ok(one)
    }

    pub(crate) fn move_by(&self, span: Span, unit: Unit, count: i32) -> Result<(Span, i32), Why> {
        let units = self.units(unit)?;
        if span.0 == span.1 {
            let end = self.line.end == TextEnd::Reachable || units.part.1 < self.length();
            let (at, moved) = units.walk(end, span.0, count)?;
            return Ok((Span(at, at), moved));
        }
        let from = units.at(span.0)?.0;
        let (at, moved) = units.walk(false, from, count)?;
        let to = if moved == 0 { span } else { units.at(at)? };
        Ok((to, moved))
    }

    pub(crate) fn move_end(
        &self,
        span: Span,
        endpoint: Endpoint,
        unit: Unit,
        count: i32,
    ) -> Result<(Span, i32), Why> {
        let units = self.units(unit)?;
        let (at, moved) = units.walk(true, span.end_of(endpoint), count)?;
        Ok((span.with(endpoint, at), moved))
    }

    /// The value of an attribute over `span`; an insertion point has the
    /// value of the character it is before.
    pub(crate) fn attribute(&self, span: Span, name: &str) -> Result<Value, Why> {
        let (mut from, mut to) = (span.0, span.1);
        if from == to {
            from = from.min(self.length().saturating_sub(1));
            to = from.saturating_add(1);
        }
        let mut found: Option<&Value> = None;
        for run in &self.line.runs {
            if run.span.0 > from {
                break;
            }
            let here = run.span.0 <= from && (run.span.1 > from || self.length() == 0);
            if !here {
                continue;
            }
            let value = (run.attributes.get(name)).ok_or(Why::AttributeNotRecorded)?;
            if found.is_some_and(|found| found != value) {
                return Ok(Value::Mixed);
            }
            found = Some(value);
            from = run.span.1;
            if from >= to || self.length() == 0 {
                return Ok(value.clone());
            }
        }
        Err(Why::AttributeNotRecorded)
    }

    /// The elements embedded in the text that `span` touches.
    pub(crate) fn embedded(&self, span: Span) -> Result<Vec<(&ElementId, Span)>, Why> {
        if !self.line.embedded.complete {
            return Err(Why::ListIncomplete);
        }
        let all = self.line.embedded.items.iter();
        Ok(all
            .filter(|one| {
                // An insertion point touches what the character after it does.
                one.span.0 < span.1.max(span.0.saturating_add(1)) && span.0 < one.span.1
            })
            .map(|one| (&one.element, one.span))
            .collect())
    }
}

/// Where a unit begins in the part of a text its boundaries were read in.
struct Units {
    starts: Vec<u32>,
    part: Span,
    /// The text's.
    length: u32,
}

impl Units {
    /// The unit holding `at`; the text's end is in the last one.
    fn at(&self, at: u32) -> Result<Span, Why> {
        let past = at > self.part.1 || (at == self.part.1 && at < self.length);
        if at < self.part.0 || past {
            return Err(Why::UnitNotRecorded);
        }
        let (started, later) = self
            .starts
            .split_at(self.starts.partition_point(|start| *start <= at));
        let end = later.first().copied().unwrap_or(self.part.1);
        Ok(Span(started.last().copied().unwrap_or(0), end))
    }

    /// Walks `count` starts from `at`, and the part's end for `end`, as far
    /// as the text goes.
    fn walk(&self, end: bool, mut at: u32, count: i32) -> Result<(u32, i32), Why> {
        if at < self.part.0 || at > self.part.1 {
            return Err(Why::UnitNotRecorded);
        }
        let last = end.then_some(&self.part.1);
        let step = count.signum();
        let mut moved = 0;
        while moved != count {
            let next = if step > 0 {
                let mut stops = self.starts.iter().chain(last);
                stops.find(|stop| **stop > at)
            } else {
                let mut stops = last.into_iter().chain(self.starts.iter().rev());
                stops.find(|stop| **stop < at)
            };
            let Some(next) = next else { break };
            at = *next;
            moved = moved.saturating_add(step);
        }
        let further = if step > 0 {
            self.part.1 < self.length
        } else {
            self.part.0 > 0
        };
        if moved != count && further {
            return Err(Why::UnitNotRecorded);
        }
        Ok((at, moved))
    }
}

#[cfg(test)]
mod tests {
    use super::Text;
    use crate::format::{Span, TextLine};

    fn text(content: &str) -> Text {
        let line: TextLine = serde_json::from_value(serde_json::json!({
            "t0": 0, "t1": 1, "element": "box", "model": "uia", "content": content,
            "runs": [], "selection": {"complete": false, "items": []},
            "caret": "unrecorded", "visible": {"complete": false, "items": []},
            "boundaries": {}, "end": "reachable", "embedded": {"complete": true, "items": []}
        }))
        .expect("a text line");
        Text::parse(line).expect("a text")
    }

    #[test]
    fn a_span_inside_the_text_reads_it() {
        assert_eq!(text("hello").text(Span(1, 4), None), Ok("ell".to_owned()));
        assert_eq!(text("hello").text(Span(1, 4), Some(2)), Ok("el".to_owned()));
    }

    #[test]
    #[should_panic(expected = "the world issued Span(4, 2), outside a text of length 5")]
    fn a_reversed_span_fails_the_replay() {
        let _ = text("hello").text(Span(4, 2), None);
    }

    #[test]
    #[should_panic(expected = "the world issued Span(0, 9), outside a text of length 5")]
    fn a_span_past_the_text_it_was_issued_on_fails_the_replay() {
        let _ = text("hello world").keeps(Span(2, 9), &text("hello"));
    }

    #[test]
    fn a_text_now_shorter_than_the_span_does_not_keep_it() {
        assert!(!text("hi").keeps(Span(2, 5), &text("hello")));
        assert!(text("hello there").keeps(Span(2, 5), &text("hello")));
    }
}
