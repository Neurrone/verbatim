//! The executor's steps over a text. Each step reads what it needs into a
//! [`Raw`], by calls ([`Segment::gather`]) or by a remote program, and one
//! assembly makes its answer from it ([`Segment::assemble`]).

use std::cmp::Ordering;
use verbatim_windows_calls::api::uia::Endpoint;

use verbatim_model::{TerminalText, TextUnit};
use verbatim_protocol::peer::batch::{
    CaretAt, Chunk, Chunks, Done, HeldSelection, Missing, Moved, Op, Order, Point, PointOf,
    RangeText, SelectionEdge, StepOutcome, StepRefusal, Through, VisibleText,
};
use verbatim_protocol::peer::{Id, IdRef, Time};
use verbatim_protocol::peer::{NodeWindow, NonEmpty};

use super::{Answered, Segment, UNSUPPORTED, Unanswered, missed};
use crate::arena::{Held, Node};
use crate::platform::Apis;
use crate::platform::{CallError, Platform};
use crate::run::Found;
use crate::text::{Text, Unit, small};
use crate::values::Object;
use verbatim_model::DEFECT_TARGET;
use verbatim_protocol::peer::Failure;

/// A text step's subject has no text: an MSAA object, or an element with
/// no text pattern.
const NO_TEXT: Unanswered = Unanswered::Refused(StepRefusal::NoText);

/// A node's text.
pub(crate) fn text_of<'a, P: Apis>(
    platform: &'a mut Platform<P>,
    node: &'a Node<P>,
) -> Answered<Text<'a, P>> {
    match node.object() {
        Object::Uia(element) => Ok(Text { platform, element }),
        // TODO(port): an edit control's text (the product phase).
        Object::Msaa(_) => Err(NO_TEXT),
    }
}

/// Whether an element's whole text was read, which a `Caret` that may
/// adopt another node asks: one with no text pattern, gone, or whose read
/// failed, has none, so the step adopts. A failure is taken here, so
/// logged here; gone is a race, not logged.
fn has_document<P: Apis>(platform: &mut Platform<P>, element: &P::Element) -> bool {
    match platform.document(element) {
        Ok(Some(_)) => true,
        Ok(None) | Err(CallError::Gone) => false,
        Err(error @ (CallError::Failed(_) | CallError::Refused | CallError::Defect)) => {
            error.log_taken("a document read; the caret's step adopts");
            false
        }
    }
}

/// A place in a text, the start of no chunk.
const fn place<P: Apis>(at: P::Range) -> Held<P> {
    Held::Point {
        at,
        text: String::new(),
    }
}

/// What a text step reads, before it is assembled into its answer
/// ([`Segment::take_program_reads`]): the platform's ranges and the values read of
/// them, the same whether calls read them or a remote program did.
#[derive(Debug)]
pub enum Raw<R> {
    /// A `Caret`'s: the selection, `None` when the provider gives none.
    Caret(Option<CaretRead<R>>),
    /// A `ReadText`'s.
    ReadText(TextRead<R>),
    /// A `ReadRange`'s.
    ReadRange {
        /// The range's text.
        text: String,
        /// Whether it was cut.
        truncated: bool,
    },
    /// A `Select`'s: when the selection was made.
    Select(Time),
    /// A `Visible`'s.
    Visible(VisibleRead<R>),
    /// A `Move`'s.
    Move(MoveRead<R>),
    /// A `ComparePoints`'s: where the point lies by the other.
    ComparePoints(Ordering),
}

/// What a `Caret` read of a selection.
#[derive(Debug)]
pub struct CaretRead<R> {
    /// The selection.
    pub range: R,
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
    /// A text read found no unit (`docs/design/protocol.md`, the text
    /// read's units), or a read was of another step's kind, a defect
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
        let (node, raw) = self.gather(platform, op)?;
        Ok(self.assemble(op, node.window, raw, found)?)
    }

    /// Reads by calls what a text step needs, with the node whose text it
    /// reads.
    pub(super) fn gather(
        &mut self,
        platform: &mut Platform<P>,
        op: &Op,
    ) -> Answered<(Node<P>, Raw<P::Range>)> {
        Ok(match op {
            Op::Caret(step) => {
                let mut node = self.one(platform, &step.subject)?;
                if let Some(adopt) = &step.adopt
                    && let Ok(text) = text_of(platform, &node)
                    && !has_document(text.platform, text.element)
                {
                    node = self.node_by_id(platform, adopt)?;
                }
                let read = Self::caret(platform, &node, step.char_offset)?;
                (node, Raw::Caret(read))
            }
            Op::ReadText(step) => {
                let node = self.one(platform, &step.subject)?;
                let mut at = self.point(platform, &node, &step.at)?;
                let mut text = text_of(platform, &node)?;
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
                let read = TextRead {
                    units,
                    end,
                    moved,
                    char_offset,
                };
                (node, Raw::ReadText(read))
            }
            Op::ReadRange(step) => {
                let node = self.one(platform, &step.subject)?;
                let ends = (&step.start, &step.end, step.through.as_ref());
                let range = self.range(platform, &node, ends)?;
                let (text, truncated) = text_of(platform, &node)?.range(&range)?;
                (node, Raw::ReadRange { text, truncated })
            }
            Op::Select(step) => {
                let node = self.one(platform, &step.subject)?;
                let ends = (&step.start, &step.end, step.through.as_ref());
                let range = self.range(platform, &node, ends)?;
                let began = platform.now();
                // A refused select is the call's failure, as NVDA's
                // `updateSelection` lets UI Automation's error rise
                // (`NVDAObjects/UIA/__init__.py` 1133 to 1134).
                platform.select(&range)?;
                (node, Raw::Select(began))
            }
            Op::Visible(step) => {
                let node = self.one(platform, &step.subject)?;
                let read = Self::visible(platform, &node)?;
                (node, Raw::Visible(read))
            }
            Op::Move(step) => {
                let node = self.one(platform, &step.subject)?;
                let from = self.point(platform, &node, &step.at)?;
                let mut text = text_of(platform, &node)?;
                let (to, moved) = text.moved(&from, step.movement)?;
                let char_offset = step.char_offset.then(|| text.char_offset(&to));
                let char_offset = char_offset.transpose()?;
                let read = MoveRead {
                    from,
                    to,
                    moved,
                    char_offset,
                };
                (node, Raw::Move(read))
            }
            Op::ComparePoints(step) => {
                let node = self.one(platform, &step.subject)?;
                let points = (&step.point, &step.than);
                let order = self.compare(platform, &node, points)?;
                (node, Raw::ComparePoints(order))
            }
            // TODO(port): the steps of the selection, sentence, search,
            // location and terminal colour features (the product phase), and
            // the default action (the commands phase).
            Op::Read(_)
            | Op::Test(_)
            | Op::Related(_)
            | Op::Ancestors(_)
            | Op::Descendants(_)
            | Op::IsOneOf(_)
            | Op::Activate(_)
            | Op::TakeFocus(_)
            | Op::CompareSelection(_)
            | Op::Locate(_)
            | Op::MoveBySentence(_)
            | Op::FindText(_)
            | Op::ReadColours(_) => return Err(UNSUPPORTED),
        })
    }

    /// A text step's answer from what it read of the text of a node in
    /// `window`, the points it names kept in the arena: one assembly for a
    /// step, whatever read it. A read of another step's kind fails it.
    pub(super) fn assemble(
        &mut self,
        op: &Op,
        window: NodeWindow,
        raw: Raw<P::Range>,
        found: &mut Found,
    ) -> Result<Done, Unassembled> {
        Ok(match (op, raw) {
            (Op::Caret(_), Raw::Caret(read)) => {
                let read = read.ok_or(Unassembled::NotThere(Missing::Object))?;
                Done::Caret(self.caret_at(window, read, found))
            }
            (Op::ReadText(step), Raw::ReadText(read)) => {
                // A read that found no unit fails (`docs/design/protocol.md`, the
                // text read's units).
                let mut units =
                    NonEmpty::new(read.units).ok_or(Unassembled::Failed(Failure::NoUnit))?;
                let start = units.first().start.clone();
                let padded = step.trim.then(|| units.iter_mut().flat_map(trim).collect());
                for (of, at) in [(PointOf::ChunkStart, start), (PointOf::ChunkEnd, read.end)] {
                    let id = self.keep(place(at));
                    found.points.push((of, id));
                }
                let chunks = units.map(|unit| self.chunk(window.clone(), step.unit, unit));
                Done::ReadText(Chunks {
                    moved: read.moved,
                    chunks,
                    padded,
                    char_offset: read.char_offset,
                })
            }
            (Op::ReadRange(step), Raw::ReadRange { text, truncated }) => {
                Done::ReadRange(if step.trim {
                    let trimmed = TerminalText::unpadded(&text);
                    RangeText {
                        text: trimmed.text,
                        truncated,
                        padded: Some(trimmed.lengths),
                    }
                } else {
                    RangeText {
                        text,
                        truncated,
                        padded: None,
                    }
                })
            }
            (Op::Select(_), Raw::Select(began)) => Done::Select(began),
            (Op::Visible(_), Raw::Visible(read)) => {
                let shown = TerminalText::unpadded(&read.text);
                let (start_id, start) = self.anchor(window.clone(), place(read.start));
                let (end_id, end) = self.anchor(window, place(read.end));
                found.points = vec![
                    (PointOf::VisibleStart, start_id),
                    (PointOf::VisibleEnd, end_id),
                ];
                Done::Visible(VisibleText {
                    start,
                    end,
                    at_text_start: read.at_text_start,
                    text: shown.text,
                    padded: shown.lengths,
                })
            }
            (Op::Move(_), Raw::Move(read)) => {
                let (_, from) = self.anchor(window.clone(), place(read.from));
                let (id, to) = self.anchor(window, place(read.to));
                found.points.push((PointOf::Moved, id));
                found.holds = read.moved != 0;
                Done::Move(Moved {
                    moved: read.moved,
                    from,
                    to,
                    char_offset: read.char_offset,
                })
            }
            (Op::ComparePoints(_), Raw::ComparePoints(order)) => {
                Done::ComparePoints(order_of(order))
            }
            // The calls read each step's own kind, and a program's reads
            // are parsed against their steps first.
            _ => {
                tracing::error!(target: DEFECT_TARGET, kind = ?op.kind(),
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
            range: selected.range,
            caret: selected.caret,
            char_offset,
            ends,
        }))
    }

    /// The caret's answer, its points and its selection kept.
    fn caret_at(
        &mut self,
        window: NodeWindow,
        read: CaretRead<P::Range>,
        found: &mut Found,
    ) -> CaretAt {
        let (caret, caret_ref) = self.anchor(window.clone(), place(read.caret.clone()));
        let mut ids = (caret, caret);
        let mut selection = None;
        if let Some((end, at_text_start)) = read.ends {
            let (start_id, start) = self.anchor(window.clone(), place(read.caret));
            let (end_id, end) = self.anchor(window.clone(), place(end));
            ids = (start_id, end_id);
            selection = Some(HeldSelection {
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
        let (_, held) = self.anchor(window, Held::Selection(read.range));
        CaretAt {
            caret: caret_ref,
            selection,
            held,
            // UI Automation's text does not count by offsets.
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

    fn chunk(&mut self, window: NodeWindow, unit: TextUnit, read: Unit<P::Range>) -> Chunk {
        let start = Held::Point {
            at: read.start,
            text: read.text.clone(),
        };
        Chunk {
            unit,
            text: read.text,
            start: self.anchor(window, start).1,
            offset: read.offset,
            languages: read.languages,
            formats: Vec::new(),
            first: false,
            last: read.last,
            truncated: read.truncated,
        }
    }

    /// Keeps a place in the text of a node in `window` for the answer.
    fn anchor<K>(&mut self, window: NodeWindow, held: Held<P>) -> (Id, IdRef<K>) {
        let id = self.keep(held);
        (id, IdRef::sent(id, Some(window)))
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
            Point::Baseline { baseline, end } => {
                let range = self.arena.selection(baseline.id()).map_err(missed)?;
                let end = match end {
                    SelectionEdge::Start => Endpoint::Start,
                    SelectionEdge::End => Endpoint::End,
                };
                return Ok(text_of(platform, node)?.at(&range, end)?);
            }
            Point::Of(step, of) => {
                let mut points = self.earlier(*step)?.points.iter();
                let id = points.find_map(|(point, id)| (point == of).then_some(*id));
                // The batch's parse names only a point of the earlier step's
                // kind, and a done step keeps every point of its kind.
                let Some(id) = id else {
                    tracing::error!(target: DEFECT_TARGET, ?of,
                        "an earlier step did not keep a point of its kind");
                    return Err(Unanswered::Failed(Failure::Defect));
                };
                (id, 0)
            }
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
        Ok(order_of(self.compare(platform, node, points)?))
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
        // The provider will not compare points of two texts.
        let refused = |_| Unanswered::Refused(StepRefusal::OutsideText);
        text_of(platform, node)?
            .order(&point, &than)
            .map_err(refused)
    }
}

const fn order_of(order: Ordering) -> Order {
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
    for run in &mut unit.languages {
        run.end = run.end.min(end);
    }
    trimmed.lengths
}
