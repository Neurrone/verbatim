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
            Link::None | Link::Unrecorded => None,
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
        if line
            .runs
            .windows(2)
            .any(|two| two[0].span.1 > two[1].span.0)
        {
            return Err("its runs overlap".to_owned());
        }
        for (unit, boundaries) in &line.boundaries {
            if let Boundaries::Starts(starts) = boundaries {
                let first = if length == 0 { None } else { Some(&0) };
                let rising = starts.windows(2).all(|two| two[0] < two[1]);
                let inside = starts.last().is_none_or(|last| *last < length);
                if starts.first() != first || !rising || !inside {
                    return Err(format!("its {unit:?} starts are not in order from 0"));
                }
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

    fn slice(&self, span: Span) -> &[u16] {
        &self.units[span.0 as usize..span.1 as usize]
    }

    /// The text in `span`, at most `most` UTF-16 units of it.
    pub(crate) fn text(&self, span: Span, most: Option<u32>) -> Result<String, Why> {
        let end = most.map_or(span.1, |most| span.1.min(span.0.saturating_add(most)));
        String::from_utf16(self.slice(Span(span.0, end))).map_err(|_| Why::SplitsCharacter)
    }

    /// Whether `span`, made on `old`, holds the same place here: every
    /// provider agrees only where no text up to its end changed.
    pub(crate) fn keeps(&self, span: Span, old: &Self) -> bool {
        let before = Span(0, span.1);
        span.1 <= self.length() && self.slice(before) == old.slice(before)
    }

    /// The starts of every `unit`.
    fn starts(&self, unit: Unit) -> Result<Vec<u32>, Why> {
        Ok(match self.line.boundaries.get(&unit) {
            None => return Err(Why::UnitNotRecorded),
            Some(Boundaries::Starts(starts)) => starts.clone(),
            Some(Boundaries::Whole) => (0..self.length().min(1)).collect(),
            Some(Boundaries::CodePoints) => (0..)
                .zip(&self.units)
                .filter(|(_, unit)| !(0xDC00..=0xDFFF).contains(*unit))
                .map(|(start, _)| start)
                .collect(),
        })
    }

    /// The unit holding `at`; the text's end is in the last one.
    fn unit_at(&self, starts: &[u32], at: u32) -> Span {
        let next = starts.partition_point(|start| *start <= at);
        let end = starts.get(next).copied().unwrap_or_else(|| self.length());
        Span(next.checked_sub(1).map_or(0, |this| starts[this]), end)
    }

    pub(crate) fn expand(&self, span: Span, unit: Unit) -> Result<Span, Why> {
        let starts = self.starts(unit)?;
        let one = self.unit_at(&starts, span.0);
        let exact = span.0 == one.0
            && span.1 > one.1
            && (span.1 == self.length() || starts.contains(&span.1));
        // The documentation leaves an exact number of units as it is, and
        // calls the method shortening: providers differ.
        if exact {
            return Err(Why::ProviderDecides);
        }
        Ok(one)
    }

    pub(crate) fn move_by(&self, span: Span, unit: Unit, count: i32) -> Result<(Span, i32), Why> {
        let mut stops = self.starts(unit)?;
        if span.0 == span.1 {
            if self.line.end == TextEnd::Reachable {
                stops.push(self.length());
            }
            let (at, moved) = walk(&stops, span.0, count);
            return Ok((Span(at, at), moved));
        }
        let from = self.unit_at(&stops, span.0).0;
        let (at, moved) = walk(&stops, from, count);
        let to = if moved == 0 {
            span
        } else {
            self.unit_at(&stops, at)
        };
        Ok((to, moved))
    }

    pub(crate) fn move_end(
        &self,
        span: Span,
        endpoint: Endpoint,
        unit: Unit,
        count: i32,
    ) -> Result<(Span, i32), Why> {
        let mut stops = self.starts(unit)?;
        stops.push(self.length());
        let (at, moved) = walk(&stops, span.end_of(endpoint), count);
        Ok((span.with(endpoint, at), moved))
    }

    /// The value of an attribute over `span`; an insertion point has the
    /// value of the character it is before.
    pub(crate) fn attribute(&self, span: Span, name: &str) -> Result<Value, Why> {
        let (mut from, mut to) = (span.0, span.1);
        if from == to {
            from = from.min(self.length().saturating_sub(1));
            to = from + 1;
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
                one.span.0 < span.1.max(span.0 + 1) && span.0 < one.span.1
            })
            .map(|one| (&one.element, one.span))
            .collect())
    }
}

/// Walks `count` stops from `at`, as far as there are stops.
fn walk(stops: &[u32], mut at: u32, count: i32) -> (u32, i32) {
    let step = count.signum();
    let mut moved = 0;
    while moved != count {
        let next = if step > 0 {
            stops.iter().find(|stop| **stop > at)
        } else {
            stops.iter().rev().find(|stop| **stop < at)
        };
        let Some(next) = next else { break };
        at = *next;
        moved += step;
    }
    (at, moved)
}
