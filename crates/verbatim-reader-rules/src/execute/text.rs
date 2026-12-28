//! The executor's steps over a text. Each step reads what it needs into a
//! [`Raw`], by calls ([`Segment::gather`]) or by a remote program, or from
//! an edit control by window messages (`execute/edit_text.rs`), and one
//! assembly makes its answer from it ([`Segment::assemble`]).

use std::cmp::Ordering;
use std::convert::Infallible;
use verbatim_log::{self as log, Category};
use verbatim_windows_calls::api::UiaObjects;
use verbatim_windows_calls::api::program::FieldsAnswer;
use verbatim_windows_calls::api::uia::Endpoint;

use verbatim_model::{SelectionDifference, TerminalText, TextUnit};
use verbatim_protocol::peer::batch::{
    Before, Done, Missing, Op, Order, Point, PointOf, RangeText, ReaderCaretAt, ReaderChunk,
    ReaderChunks, ReaderHeldSelection, ReaderMoved, ReaderVisibleText, StepOutcome, StepPlace,
    StepRefusal, Through, UncheckedChunk,
};
use verbatim_protocol::peer::{Id, ReaderRef, Time};
use verbatim_protocol::peer::{NodeWindow, NonEmpty};

use super::edit_text::EditPlaces;
use super::{Answered, Segment, UNSUPPORTED, Unanswered, missed};
use crate::arena::{Held, Node};
use crate::platform::{Apis, CallError, Platform};
use crate::run::Found;
use crate::text::{RangeRead, Text, Unit, small};
use crate::values::Object;
use verbatim_protocol::peer::{AppFailure, Failure};

/// A text step's subject has no text: an MSAA object that is not an edit
/// control's, or an element with no text pattern.
const NO_TEXT: Unanswered = Unanswered::Refused(StepRefusal::NoText);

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
fn place<P: Apis, K: Places<P>>(at: K::Point) -> Held<P> {
    K::point(at, String::new())
}

/// What a text step reads, before it is assembled into its answer
/// ([`Segment::take_program_reads`]): the source's points `R`, a selection
/// `S` that follows the text's edits, and the
/// values read of them, the same whether calls
/// read them or a remote program did.
#[derive(Debug)]
pub enum Raw<R, E = Infallible, S = R> {
    /// A `Caret`'s: the selection, `None` when the provider gives none.
    Caret(Option<CaretRead<R, S>>),
    /// A `ReadText`'s.
    ReadText(TextRead<R>),
    /// A `ReadRange`'s.
    ReadRange(RangeRead),
    /// A `Select`'s: when the selection was made.
    Select(Time),
    /// A `Visible`'s.
    Visible(VisibleRead<R>),
    /// A `Move`'s.
    Move(MoveRead<R>),
    /// A `ComparePoints`'s: where the point lies by the other.
    ComparePoints(Ordering),
    /// A `CompareSelection`'s.
    CompareSelection(SelectionDifference),
    /// A `ReadTextWithFormatting`'s, as a program reads it; the calls answer
    /// that step themselves.
    Formatted(Box<FormattedRead<R, E>>),
}

/// A text's node with what a step read of it.
type Gathered<P> = (
    Node<P>,
    Raw<<P as UiaObjects>::Range, <P as UiaObjects>::Element>,
);

/// What a program read of a `ReadTextWithFormatting`, `E` its elements.
#[derive(Debug)]
pub struct FormattedRead<R, E> {
    /// Its units, read plain.
    pub text: TextRead<R>,
    /// The first unit's controls and formatting.
    pub fields: FieldsAnswer<R, E>,
    /// When the program was sent.
    pub began: Time,
}

/// What a `Caret` read of a selection.
#[derive(Debug)]
pub struct CaretRead<R, S = R> {
    /// The selection, which follows the text's edits.
    pub selection: S,
    /// The caret, its start.
    pub caret: R,
    /// How many characters lie before the caret, when asked.
    pub char_offset: Option<u32>,
    /// For a selection that is not empty, its end, and whether the caret is
    /// at the text's start.
    pub ends: Option<(R, bool)>,
}

/// What a `ReadText` read.
#[derive(Debug)]
pub struct TextRead<R> {
    /// The units, the first at the point read from.
    pub units: Vec<Unit<R>>,
    /// The first unit's end.
    pub end: R,
    /// How far the point was moved before the read.
    pub moved: i32,
    /// How many characters lie before the first unit, when asked.
    pub char_offset: Option<u32>,
}

/// What a `Visible` read.
#[derive(Debug)]
pub struct VisibleRead<R> {
    /// The start of what is shown.
    pub start: R,
    /// Its end.
    pub end: R,
    /// Whether it starts at the text's start.
    pub at_text_start: bool,
    /// Its text, padded as the provider gives it.
    pub text: String,
}

/// What a `Move` read.
#[derive(Debug)]
pub struct MoveRead<R> {
    /// The point moved from.
    pub from: R,
    /// The point moved to.
    pub to: R,
    /// How many units it went.
    pub moved: i32,
    /// How many characters lie before the point moved to, when asked.
    pub char_offset: Option<u32>,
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
}

impl Unassembled {
    /// The step's outcome.
    pub(super) const fn outcome(self) -> StepOutcome {
        match self {
            Self::NotThere(missing) => StepOutcome::NotThere(missing),
            Self::Failed(why) => StepOutcome::Failed(why),
        }
    }
}

impl From<Unassembled> for Unanswered {
    fn from(unassembled: Unassembled) -> Self {
        match unassembled {
            Unassembled::NotThere(missing) => Self::NotThere(missing),
            Unassembled::Failed(why) => Self::Failed(why),
        }
    }
}

impl<P: Apis> Segment<'_, P> {
    pub(super) fn text_step(
        &mut self,
        platform: &mut Platform<P>,
        op: &Op,
        found: &mut Found,
    ) -> Answered<Done> {
        let node = self.text_node(platform, op)?;
        if crate::edit::answers(platform, &node)? {
            let raw = self.gather_edit(platform, &node, op)?;
            return Ok(self.assemble::<EditPlaces, _>(op, node.window, raw, found)?);
        }
        let raw = self.gather_uia(platform, &node, op)?;
        Ok(self.assemble::<UiaPlaces, _>(op, node.window, raw, found)?)
    }

    /// The node whose text a text step reads; a step no source answers is
    /// refused before its subject is found.
    fn text_node(&mut self, platform: &mut Platform<P>, op: &Op) -> Answered<Node<P>> {
        let subject = match op {
            Op::Caret(step) => step.subject.named(),
            Op::ReadText(step) => step.subject.named(),
            Op::ReadRange(step) => step.subject.named(),
            Op::Select(step) => step.subject.named(),
            Op::Visible(step) => step.subject.named(),
            Op::Move(step) => step.subject.named(),
            Op::ComparePoints(step) => step.subject.named(),
            Op::CompareSelection(step) => step.subject.named(),
            // TODO(port): the sentence steps (the text phase), the location
            // steps and the default action (the review phase), and the search
            // and terminal colour steps (the terminals phase).
            Op::Read(_)
            | Op::Test(_)
            | Op::PathFrom(_)
            | Op::UiaControllerFor(_)
            | Op::Ancestors(_)
            | Op::Subtree(_)
            | Op::Resume(_)
            | Op::IsOneOf(_)
            | Op::Activate(_)
            | Op::TakeFocus(_)
            | Op::Locate(_)
            | Op::MoveBySentence(_)
            | Op::FindText(_)
            | Op::ReadTextWithFormatting(_)
            | Op::ReadColours(_) => return Err(UNSUPPORTED),
        };
        self.one(platform, subject)
    }

    /// Reads by calls what a text step needs of a UI Automation text, with
    /// the node whose text it reads.
    pub(super) fn gather(&mut self, platform: &mut Platform<P>, op: &Op) -> Answered<Gathered<P>> {
        let node = self.text_node(platform, op)?;
        let raw = self.gather_uia(platform, &node, op)?;
        Ok((node, raw))
    }

    /// Reads by calls what a text step needs of `node`'s UI Automation
    /// text.
    fn gather_uia(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        op: &Op,
    ) -> Answered<Raw<P::Range, P::Element>> {
        Ok(match op {
            Op::Caret(step) => Raw::Caret(Self::caret(platform, node, step.char_offset)?),
            Op::ReadText(step) => {
                let mut at = self.point(platform, node, &step.at)?;
                let mut text = text_of(platform, node)?;
                let mut moved = 0;
                if let Some(movement) = step.movement {
                    (at, moved) = text.moved(&at, movement)?;
                }
                let units = if step.whole {
                    vec![text.span(&at, step.unit, step.count)?]
                } else {
                    text.units(&at, step.unit, step.count)?
                };
                let first = units.first().ok_or(Unanswered::Failed(Failure::NoUnit))?;
                let end = text.at(&first.range, Endpoint::End)?;
                let char_offset = step.char_offset.then(|| text.char_offset(&first.start));
                let char_offset = char_offset.transpose()?;
                Raw::ReadText(TextRead {
                    units,
                    end,
                    moved,
                    char_offset,
                })
            }
            Op::ReadRange(step) => {
                let ends = (&step.start, &step.end, step.through.as_ref());
                let range = self.range(platform, node, ends)?;
                Raw::ReadRange(text_of(platform, node)?.range_read(&range)?)
            }
            Op::Select(step) => {
                let ends = (&step.start, &step.end, step.through.as_ref());
                let range = self.range(platform, node, ends)?;
                let began = platform.now().map_err(Into::into)?;
                // A refused select is the call's failure, as NVDA's
                // `updateSelection` lets UI Automation's error rise
                // (`NVDAObjects/UIA/__init__.py` 1133 to 1134).
                platform.select(&range)?;
                Raw::Select(began)
            }
            Op::Visible(_) => Raw::Visible(Self::visible(platform, node)?),
            Op::Move(step) => {
                let from = self.point(platform, node, &step.at)?;
                let mut text = text_of(platform, node)?;
                let (to, moved) = text.moved(&from, step.movement)?;
                let char_offset = step.char_offset.then(|| text.char_offset(&to));
                let char_offset = char_offset.transpose()?;
                Raw::Move(MoveRead {
                    from,
                    to,
                    moved,
                    char_offset,
                })
            }
            Op::ComparePoints(step) => {
                Raw::ComparePoints(self.compare(platform, node, (&step.point, &step.than))?)
            }
            Op::CompareSelection(step) => {
                let new = self.range_after(step.after)?;
                let old = self.range_before(&step.before)?;
                Raw::CompareSelection(Self::compared(platform, node, (&new, &old), step.whole)?)
            }
            // `text_node` refused the rest.
            Op::Read(_)
            | Op::Test(_)
            | Op::PathFrom(_)
            | Op::UiaControllerFor(_)
            | Op::Ancestors(_)
            | Op::Subtree(_)
            | Op::Resume(_)
            | Op::IsOneOf(_)
            | Op::Activate(_)
            | Op::TakeFocus(_)
            | Op::Locate(_)
            | Op::MoveBySentence(_)
            | Op::FindText(_)
            | Op::ReadTextWithFormatting(_)
            | Op::ReadColours(_) => return Err(UNSUPPORTED),
        })
    }

    /// A text step's answer from what it read of the text of a node in
    /// `window`, the points it names kept in the arena: one assembly for a
    /// step, whatever read it. A read of another step's kind fails it.
    pub(super) fn assemble<K: Places<P>, E>(
        &mut self,
        op: &Op,
        window: NodeWindow,
        raw: Raw<K::Point, E, K::Selection>,
        found: &mut Found,
    ) -> Result<Done, Unassembled> {
        Ok(match (op, raw) {
            (Op::Caret(_), Raw::Caret(read)) => {
                let read = read.ok_or(Unassembled::NotThere(Missing::Object))?;
                Done::Caret(self.caret_at::<K>(window, read, found))
            }
            (Op::ReadText(step), Raw::ReadText(read)) => {
                // A read that found no unit fails.
                let mut units =
                    NonEmpty::new(read.units).ok_or(Unassembled::Failed(Failure::NoUnit))?;
                let start = units.first().start.clone();
                let padded = step.trim.then(|| units.iter_mut().flat_map(trim).collect());
                for (of, at) in [(PointOf::ChunkStart, start), (PointOf::ChunkEnd, read.end)] {
                    let id = self.keep(place::<P, K>(at));
                    found.points.push((of, id));
                }
                let chunks =
                    units.try_map(|unit| self.chunk::<K>(window.clone(), step.unit, unit))?;
                Done::ReadText(ReaderChunks {
                    moved: read.moved,
                    chunks,
                    padded,
                    char_offset: read.char_offset,
                })
            }
            (
                Op::ReadRange(step),
                Raw::ReadRange(RangeRead {
                    text,
                    truncated,
                    characters,
                }),
            ) => Done::ReadRange(if step.trim {
                let trimmed = TerminalText::unpadded(&text);
                RangeText {
                    text: trimmed.text,
                    truncated,
                    characters,
                    padded: Some(trimmed.lengths),
                }
            } else {
                RangeText {
                    text,
                    truncated,
                    characters,
                    padded: None,
                }
            }),
            (Op::Select(_), Raw::Select(began)) => Done::Select(began),
            (Op::Visible(_), Raw::Visible(read)) => {
                let shown = TerminalText::unpadded(&read.text);
                let (start_id, start) = self.anchor(window.clone(), place::<P, K>(read.start));
                let (end_id, end) = self.anchor(window, place::<P, K>(read.end));
                found.points = vec![
                    (PointOf::VisibleStart, start_id),
                    (PointOf::VisibleEnd, end_id),
                ];
                Done::Visible(ReaderVisibleText {
                    start,
                    end,
                    at_text_start: read.at_text_start,
                    text: shown.text,
                    padded: shown.lengths,
                })
            }
            (Op::Move(_), Raw::Move(read)) => {
                let (_, from) = self.anchor(window.clone(), place::<P, K>(read.from));
                let (id, to) = self.anchor(window, place::<P, K>(read.to));
                found.points.push((PointOf::Moved, id));
                found.holds = read.moved != 0;
                Done::Move(ReaderMoved {
                    moved: read.moved,
                    from,
                    to,
                    char_offset: read.char_offset,
                })
            }
            (Op::ComparePoints(_), Raw::ComparePoints(order)) => {
                Done::ComparePoints(order_of(order))
            }
            (Op::CompareSelection(_), Raw::CompareSelection(difference)) => {
                Done::CompareSelection(difference)
            }
            // The calls read each step's own kind, and a program's reads
            // are parsed against their steps first.
            _ => {
                log::defect!(Category::Uia, kind = ?op.kind(),
                    "a text step's read is of another step's kind");
                return Err(Unassembled::Failed(Failure::Defect));
            }
        })
    }

    /// Reads where the caret and the selection are.
    fn caret(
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
    fn caret_at<K: Places<P>>(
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
    fn visible(platform: &mut Platform<P>, node: &Node<P>) -> Answered<VisibleRead<P::Range>> {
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

    fn chunk<K: Places<P>>(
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
    fn range(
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
    fn compared(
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
    fn compare(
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
    match error {
        CallError::Failed(AppFailure::Code(_)) => Unanswered::Refused(StepRefusal::OutsideText),
        other @ (CallError::Gone(_)
        | CallError::Failed(_)
        | CallError::Refused
        | CallError::Defect
        | CallError::Missed(_)) => other.into(),
    }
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
fn trim<R>(unit: &mut Unit<R>) -> Vec<(u32, u32)> {
    let trimmed = TerminalText::unpadded(&unit.text);
    unit.text = trimmed.text;
    let end = small(unit.text.len());
    unit.offset = unit.offset.min(end);
    trimmed.lengths
}
