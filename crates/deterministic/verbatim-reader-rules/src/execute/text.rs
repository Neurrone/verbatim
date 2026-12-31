//! What the executor's steps over a text are made of: the points they name, reads by
//! calls, and how the places read are kept. What each step
//! does is in `execute/steps.rs`, and an edit control's text is in
//! `execute/edit_text.rs`.

use std::cmp::Ordering;
use verbatim_log::{self as log, Category};
use verbatim_windows_calls::api::uia::Endpoint;

use verbatim_model::{SelectionDifference, TerminalText, TextUnit};
use verbatim_protocol::peer::NodeWindow;
use verbatim_protocol::peer::batch::{
    Before, Missing, Order, Point, PointOf, ReaderCaretAt, ReaderChunk, ReaderHeldSelection,
    StepOutcome, StepPlace, StepRefusal, Through, UncheckedChunk,
};
use verbatim_protocol::peer::{Id, ReaderRef};

use super::steps::{CaretRead, VisibleRead};
use super::{Answered, Segment, Unanswered, missed};
use crate::arena::{Held, Node};
use crate::platform::{Apis, CallError, Platform};
use crate::run::Found;
use crate::text::{Text, Unit, small};
use crate::values::Object;
use verbatim_protocol::peer::{AppFailure, Failure};

/// A text step's subject has no text: an MSAA object that is not an edit
/// control's, or an element with no text pattern.
const NO_TEXT: Unanswered = Unanswered::Refused(StepRefusal::NoText);

/// A comparison's places are not of one text.
pub(super) const OUTSIDE_TEXT: Unanswered = Unanswered::Refused(StepRefusal::OutsideText);

/// A node's UI Automation text. An edit control's is read apart
/// ([`crate::edit::answers`]).
pub(crate) fn text_of<'a, P: Apis>(
    platform: &'a mut Platform<P>,
    node: &'a Node<P>,
) -> Answered<Text<'a, P>> {
    match node.object() {
        Object::Uia(element) => Ok(Text { platform, element }),
        Object::Msaa(_) => Err(NO_TEXT),
    }
}

/// How a text's places, as a step read them, are kept for its answer: a UI
/// Automation range, or an edit control's offset and selection
/// (`execute/edit_text.rs`).
pub(crate) trait Places<P: Apis> {
    /// A point.
    type Point: Clone;
    /// A selection that follows the edits of the text, where a source has
    /// one.
    type Selection;
    /// What the arena keeps of `at`, with the text read from it.
    fn point(at: Self::Point, text: String) -> Held<P>;
    /// What the arena keeps of the selection from `start` to `end`.
    fn selection(range: Self::Selection, start: Self::Point, end: Self::Point) -> Held<P>;
}

/// A UI Automation text's places: ranges.
pub(crate) enum UiaPlaces {}

impl<P: Apis> Places<P> for UiaPlaces {
    type Point = P::Range;
    type Selection = P::Range;

    fn point(at: P::Range, text: String) -> Held<P> {
        Held::Point { at, text }
    }

    fn selection(range: P::Range, start: P::Range, end: P::Range) -> Held<P> {
        Held::Selection { range, start, end }
    }
}

/// A place in a text, the start of no chunk.
pub(super) fn place<P: Apis, K: Places<P>>(at: K::Point) -> Held<P> {
    K::point(at, String::new())
}

/// Why an assembly, which makes no call, gives its step no answer: an
/// object not there or a failure, with no refusal to carry, each the
/// step's outcome as it stands.
#[derive(Clone, Copy, Debug)]
pub(super) enum Unassembled {
    /// A caret read found no caret: its object is not there.
    NotThere(Missing),
    /// A text read found no unit, or a read was of another step's kind, a defect
    /// logged where it was found.
    Failed(Failure),
    /// A comparison's places are not of one text.
    OutsideText,
}

impl Unassembled {
    /// The step's outcome.
    pub(super) const fn outcome(self) -> StepOutcome {
        match self {
            Self::NotThere(missing) => StepOutcome::NotThere(missing),
            Self::Failed(why) => StepOutcome::Failed(why),
            Self::OutsideText => StepOutcome::Refused(StepRefusal::OutsideText),
        }
    }
}

impl From<Unassembled> for Unanswered {
    fn from(unassembled: Unassembled) -> Self {
        match unassembled {
            Unassembled::NotThere(missing) => Self::NotThere(missing),
            Unassembled::Failed(why) => Self::Failed(why),
            Unassembled::OutsideText => OUTSIDE_TEXT,
        }
    }
}

impl<P: Apis> Segment<'_, P> {
    /// Reads where the caret and the selection are.
    pub(super) fn caret(
        platform: &mut Platform<P>,
        node: &Node<P>,
        char_offset: bool,
    ) -> Answered<Option<CaretRead<P::Range>>> {
        let mut text = text_of(platform, node)?;
        let Some(selected) = text.selected()? else {
            return Ok(None);
        };
        let char_offset = char_offset.then(|| text.char_offset(&selected.caret));
        let char_offset = char_offset.transpose()?;
        let mut ends = None;
        if !selected.empty {
            let top = text.edge(Endpoint::Start)?;
            let at_text_start = text.order(&selected.caret, &top)?.is_eq();
            ends = Some((text.at(&selected.range, Endpoint::End)?, at_text_start));
        }
        Ok(Some(CaretRead {
            selection: selected.range,
            caret: selected.caret,
            char_offset,
            ends,
        }))
    }

    /// The caret's answer, its points and its selection kept.
    pub(super) fn caret_at<K: Places<P>>(
        &mut self,
        window: NodeWindow,
        read: CaretRead<K::Point, K::Selection>,
        found: &mut Found,
    ) -> ReaderCaretAt {
        let (caret, caret_ref) = self.anchor(window.clone(), place::<P, K>(read.caret.clone()));
        let mut ids = (caret, caret);
        let mut selection = None;
        // The selection's ends, the caret alone when it is empty.
        let mut ends = (read.caret.clone(), read.caret.clone());
        if let Some((end, at_text_start)) = read.ends {
            ends.1 = end.clone();
            let (start_id, start) = self.anchor(window.clone(), place::<P, K>(read.caret));
            let (end_id, end) = self.anchor(window.clone(), place::<P, K>(end));
            ids = (start_id, end_id);
            selection = Some(ReaderHeldSelection {
                start,
                end,
                at_text_start,
            });
        }
        found.holds = selection.is_some();
        found.points = vec![
            (PointOf::Caret, caret),
            (PointOf::SelectionStart, ids.0),
            (PointOf::SelectionEnd, ids.1),
        ];
        let (start, end) = ends;
        let (_, held) = self.anchor(window, K::selection(read.selection, start, end));
        ReaderCaretAt {
            caret: caret_ref,
            selection,
            held,
            // TODO(port): an edit control's offsets, which `Edit`'s
            // `event_caret` compares (`NVDAObjects/window/edit.py` 1068 to
            // 1081), with the caret event's handler.
            offsets: None,
            char_offset: read.char_offset,
        }
    }

    /// Reads what is shown of a text.
    pub(super) fn visible(
        platform: &mut Platform<P>,
        node: &Node<P>,
    ) -> Answered<VisibleRead<P::Range>> {
        let mut text = text_of(platform, node)?;
        let shown = text.platform.visible(text.element)?.ok_or(NO_TEXT)?;
        let range = match (shown.first(), shown.last()) {
            (Some(first), Some(last)) => {
                text.platform
                    .set_end(first, Endpoint::End, last, Endpoint::End)?
            }
            _ => text.platform.document(text.element)?.ok_or(NO_TEXT)?,
        };
        let top = text.edge(Endpoint::Start)?;
        let (start, end) = (
            text.at(&range, Endpoint::Start)?,
            text.at(&range, Endpoint::End)?,
        );
        let at_text_start = text.order(&start, &top)?.is_eq();
        let text = text.range(&range)?.0;
        Ok(VisibleRead {
            start,
            end,
            at_text_start,
            text,
        })
    }

    pub(super) fn chunk<K: Places<P>>(
        &mut self,
        window: NodeWindow,
        unit: TextUnit,
        read: Unit<K::Point>,
    ) -> Result<ReaderChunk<()>, Unassembled> {
        let start = K::point(read.start, read.text.clone());
        let chunk = ReaderChunk::new(UncheckedChunk {
            unit,
            text: read.text,
            start: self.anchor(window, start).1,
            offset: read.offset,
            fields: (),
            first: false,
            last: read.last,
            truncated: read.truncated,
        });
        chunk.map_err(|broken| {
            log::defect!(
                Category::Uia,
                broken,
                "a chunk read is not one an answer holds"
            );
            Unassembled::Failed(Failure::Defect)
        })
    }

    /// Keeps a place in the text of a node in `window` for the answer.
    pub(super) fn anchor<T>(&mut self, window: NodeWindow, held: Held<P>) -> (Id, ReaderRef<T>) {
        let id = self.keep(held);
        (id, ReaderRef::sent(id, Some(window)))
    }

    pub(super) fn point(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        point: &Point,
    ) -> Answered<P::Range> {
        let (id, offset) = match point {
            Point::Start => return Ok(text_of(platform, node)?.edge(Endpoint::Start)?),
            Point::End => return Ok(text_of(platform, node)?.edge(Endpoint::End)?),
            // An offset past what a string can hold is outside the text.
            Point::Held { anchor, offset } => {
                (anchor.id(), usize::try_from(*offset).unwrap_or(usize::MAX))
            }
            // The baseline's ends were made as its caret was read, so a
            // later read takes them by no call.
            Point::Baseline { baseline, end } => {
                return self.arena.selection(baseline.id(), *end).map_err(missed);
            }
            Point::Of(step, of) => (self.earlier_point(*step, *of)?, 0),
        };
        let (at, following) = self.arena.point(id).map_err(missed)?;
        let mut text = text_of(platform, node)?;
        // An offset past the held text, or inside a character, is refused,
        // never rounded: Core takes its offsets from the chunks it was
        // answered, on their character boundaries, as NVDA's offsets are
        // whole characters of a Python string.
        let outside = Unanswered::Refused(StepRefusal::OutsideText);
        let passed = following.get(..offset).ok_or(outside)?;
        Ok(text.past(&at, passed)?)
    }

    /// The point `of` an earlier step's answer at `step` kept.
    pub(super) fn earlier_point(&self, step: StepPlace, of: PointOf) -> Answered<Id> {
        let mut points = self.earlier(step)?.points.iter();
        let id = points.find_map(|(point, id)| (*point == of).then_some(*id));
        // The batch's parse names only a point of the earlier step's kind,
        // and a done step keeps every point of its kind.
        id.ok_or_else(|| {
            log::defect!(
                Category::Uia,
                ?of,
                "an earlier step did not keep a point of its kind"
            );
            Unanswered::Failed(Failure::Defect)
        })
    }

    /// The range between two points, through the character at its later end
    /// when `through` gives the points past the characters.
    pub(super) fn range(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        (start, end, through): (&Point, &Point, Option<&Through>),
    ) -> Answered<P::Range> {
        let mut from = self.point(platform, node, start)?;
        let mut to = self.point(platform, node, end)?;
        if let Some(through) = through {
            let past = if text_of(platform, node)?.order(&from, &to)?.is_gt() {
                from = to;
                &through.start
            } else {
                &through.end
            };
            to = self.point(platform, node, past)?;
        }
        Ok(text_of(platform, node)?.between(&from, &to)?)
    }

    pub(super) fn order(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        points: (&Point, &Point),
    ) -> Answered<Order> {
        if crate::edit::answers(platform, node)? {
            return Ok(order_of(self.edit_compare(platform, node, points)?));
        }
        Ok(order_of(self.compare(platform, node, points)?))
    }

    /// The selection the caret read at `after` kept.
    pub(super) fn kept_selection(&self, after: StepPlace) -> Answered<Id> {
        let held = self.run.held_selection(after)?;
        held.ok_or(Unanswered::NotThere(Missing::Object))
    }

    /// The range of the selection the caret read at `after` kept.
    pub(super) fn range_after(&self, after: StepPlace) -> Answered<P::Range> {
        let id = self.kept_selection(after)?;
        self.arena.selection_range(id).map_err(missed)
    }

    /// The range of the selection a comparison takes as the earlier one.
    pub(super) fn range_before(&self, before: &Before) -> Answered<P::Range> {
        match before {
            Before::Baseline(held) => self.arena.selection_range(held.id()).map_err(missed),
            Before::SelectionOf(place) => self.range_after(*place),
        }
    }

    /// How the selection `new` of a node's text differs from `old`.
    pub(super) fn compared(
        platform: &mut Platform<P>,
        node: &Node<P>,
        (new, old): (&P::Range, &P::Range),
        whole: bool,
    ) -> Answered<SelectionDifference> {
        let mut text = text_of(platform, node)?;
        let start = text
            .ends((new, Endpoint::Start), (old, Endpoint::Start))
            .map_err(uncompared)?;
        let end = text
            .ends((new, Endpoint::End), (old, Endpoint::End))
            .map_err(uncompared)?;
        Ok(text.difference((new, old), (start, end), whole)?)
    }

    /// Where a point lies by another in a node's text.
    pub(super) fn compare(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        (point, than): (&Point, &Point),
    ) -> Answered<Ordering> {
        let point = self.point(platform, node, point)?;
        let than = self.point(platform, node, than)?;
        text_of(platform, node)?
            .order(&point, &than)
            .map_err(uncompared)
    }
}

/// Why two places in a text could not be compared: a provider answers an error
/// for places of two texts, and any other failure keeps its name, so that a
/// call never made, or one that timed out, is no fact about the text.
fn uncompared(error: CallError) -> Unanswered {
    if outside(error) {
        OUTSIDE_TEXT
    } else {
        error.into()
    }
}

/// Whether a comparison's failure says that its places are not of one text.
pub(super) const fn outside(error: CallError) -> bool {
    matches!(error, CallError::Failed(AppFailure::Code(_)))
}

pub(crate) const fn order_of(order: Ordering) -> Order {
    match order {
        Ordering::Less => Order::Before,
        Ordering::Equal => Order::Same,
        Ordering::Greater => Order::After,
    }
}

/// Takes the spaces from the ends of a unit's lines, and gives the lengths
/// its lines had.
pub(super) fn trim<R>(unit: &mut Unit<R>) -> Vec<(u32, u32)> {
    let trimmed = TerminalText::unpadded(&unit.text);
    unit.text = trimmed.text;
    let end = small(unit.text.len());
    unit.offset = unit.offset.min(end);
    trimmed.lengths
}
