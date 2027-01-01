//! A text a test scripts whole, from which the answer of every call UI
//! Automation takes on its ranges follows.

use verbatim_windows_calls::api::Call;
use verbatim_windows_calls::api::uia::{Endpoint, TextUnit, UiaCall};
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::utf16::Utf16;

use super::{Json, Script, el, name_of};

/// An element's text, with the fact that says it.
pub(super) struct Document {
    units: Vec<u16>,
    fact: usize,
}

/// A range of a document's text, by its UTF-16 offsets.
#[derive(Clone, Copy)]
pub(super) struct Span {
    of: ObjectId,
    from: usize,
    to: usize,
}

impl Span {
    const fn at(self, end: Endpoint) -> usize {
        match end {
            Endpoint::Start => self.from,
            Endpoint::End => self.to,
        }
    }

    /// The range with `end` moved to `to`, which takes the other end along
    /// when it passes it.
    fn moved(self, end: Endpoint, to: usize) -> Self {
        let (from, to) = match end {
            Endpoint::Start => (to, self.to.max(to)),
            Endpoint::End => (self.from.min(to), to),
        };
        Self { from, to, ..self }
    }
}

impl Document {
    /// Where each unit starts, the first at 0: a line after a line break, and
    /// a word there and after a space.
    #[track_caller]
    fn starts(&self, unit: TextUnit) -> Vec<usize> {
        let [cr, lf, space] = b"\r\n ".map(u16::from);
        let starts = |at: &usize| {
            let (before, here) = (self.units[at - 1], self.units[*at]);
            let line = before == lf || before == cr && here != lf;
            match unit {
                TextUnit::Character => true,
                TextUnit::Line => line,
                TextUnit::Word => line || before == space && ![space, cr, lf].contains(&here),
                _ => panic!("a scripted document has no {unit:?}"),
            }
        };
        let after = (1..self.units.len()).filter(starts);
        std::iter::once(0).chain(after).collect()
    }
}

impl Script {
    /// `element`'s text is `text`, and what the calls answer for its ranges
    /// follows from it, as UI Automation defines them, unless another fact
    /// answers a call. A move stops at the last unit's start.
    #[track_caller]
    pub(crate) fn document_of(&mut self, element: ObjectId, text: &str) -> &mut Self {
        let units: Vec<u16> = text.encode_utf16().collect();
        let whole = units.len();
        let fact = self.fact(format!("document_of({element:?}): {whole} units"));
        self.documents.insert(element, Document { units, fact });
        let whole = self.span(element, 0, whole);
        self.document(element, Ok(Some(whole)))
    }

    /// The range of `element`'s document from the offset `from` to `to`.
    pub(crate) fn span(&mut self, element: ObjectId, from: usize, to: usize) -> ObjectId {
        let range = el(format!("{} {from} to {to}", name_of(element)).leak());
        let span = Span {
            of: element,
            from,
            to,
        };
        self.spans.insert(range, span);
        range
    }

    /// What `call` answers of a document's range, and the range a change
    /// makes it: none for a call of no such range.
    #[track_caller]
    pub(super) fn of_document(&mut self, call: &Call) -> Option<(Json, Option<ObjectId>)> {
        let Call::Uia(call) = call else {
            return None;
        };
        let (range, other) = match call {
            UiaCall::Text { range, .. }
            | UiaCall::ExpandToEnclosingUnit { range, .. }
            | UiaCall::Move { range, .. }
            | UiaCall::MoveEndpointByUnit { range, .. } => (range, range),
            UiaCall::CompareEndpoints { range, other, .. }
            | UiaCall::MoveEndpointByRange { range, other, .. } => (range, other),
            _ => return None,
        };
        let (span, other) = (*self.spans.get(range)?, *self.spans.get(other)?);
        let document = self.documents.get(&span.of)?;
        let place = |at: usize| i32::try_from(at).expect("a place in a scripted text");
        let done = |answer| Json::of(&Ok::<_, i32>(answer)).ok();
        let (answer, to) = match call {
            UiaCall::Text { most, .. } => {
                let text = &document.units[span.from..span.to];
                // -1 asks for the whole text.
                let most = usize::try_from(*most).unwrap_or(text.len());
                let text = text[..text.len().min(most)].to_vec();
                (Json::of(&Ok::<_, i32>(Utf16::new(text))).ok(), None)
            }
            UiaCall::CompareEndpoints { end, other_end, .. } => (
                done(place(span.at(*end)) - place(other.at(*other_end))),
                None,
            ),
            UiaCall::MoveEndpointByRange { end, other_end, .. } => {
                let to = span.moved(*end, other.at(*other_end));
                (Json::of(&Ok::<_, i32>(())).ok(), Some(to))
            }
            UiaCall::MoveEndpointByUnit {
                end,
                unit: TextUnit::Character,
                count,
                ..
            } => {
                let from = span.at(*end);
                let last = document.units.len();
                let to = usize::try_from(place(from) + count).map_or(0, |to| to.min(last));
                let went = place(to) - place(from);
                (done(went), Some(span.moved(*end, to)))
            }
            UiaCall::ExpandToEnclosingUnit { unit, .. } => {
                let starts = document.starts(*unit);
                let next = starts.partition_point(|start| *start <= span.from);
                let last = document.units.len();
                let to = Span {
                    from: starts[next - 1],
                    to: starts.get(next).copied().unwrap_or(last),
                    ..span
                };
                (Json::of(&Ok::<_, i32>(())).ok(), Some(to))
            }
            UiaCall::Move { unit, count, .. } => {
                let starts = document.starts(*unit);
                let at = starts.partition_point(|start| *start <= span.from) - 1;
                let to = usize::try_from(place(at) + count);
                let to = to.map_or(0, |to| to.min(starts.len() - 1));
                let (from, went) = (starts[to], place(to) - place(at));
                (
                    done(went),
                    Some(Span {
                        from,
                        to: from,
                        ..span
                    }),
                )
            }
            _ => return None,
        };
        self.facts[document.fact].read = true;
        let to = to.map(|to| self.span(to.of, to.from, to.to));
        Some((answer?, to))
    }
}
