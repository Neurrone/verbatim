//! What the readers do for each step over a text, in one place: what is read of it
//! ([`Raw`]), whether a program may run it ([`fusable`]) and by what bound
//! ([`TABLE`]), what the program is asked ([`Fused::shape`]) and how its answer is
//! parsed ([`parse`]), the same read by calls and by an edit control's window
//! messages, and the one answer made of either read ([`Segment::assemble`]).
//! `programs/table.rs`, "Adding a kind", says what a new step needs.

use std::cmp::Ordering;
use std::convert::Infallible;

use verbatim_log::{self as log, Category};
use verbatim_model::steps::MAX_UNITS;
use verbatim_model::{SelectionDifference, TerminalText};
use verbatim_protocol::peer::batch::{
    self, Before, Done, Missing, Op, Part, PointOf, RangeText, ReaderChunks, ReaderMoved,
    ReaderVisibleText, TextOp, When,
};
use verbatim_protocol::peer::{Failure, Id, NodeWindow, NonEmpty, Time};
use verbatim_windows_calls::api::program::{
    Fields, FieldsAnswer, MoveAnswer, Movement, Of, Reading, Shape, Spot, StepRead, VisibleAnswer,
};
use verbatim_windows_calls::api::uia::{Endpoint, TextUnit};

use super::edit_text::{EditPlaces, edit_difference, unit_offsets};
use super::formatted::fields;
use super::text::{
    OUTSIDE_TEXT, Places, UiaPlaces, Unassembled, order_of, outside, place, text_of, trim,
};
use super::{Answered, Segment, UNSUPPORTED, Unanswered, missed};
use crate::arena::Node;
use crate::edit::EditText;
use crate::platform::{Apis, Platform};
use crate::programs::read::{
    Decoded, counted, range, read_caret, read_difference, read_text, utf16,
};
use crate::programs::table::{self, Bound, TextThenFields, table};
use crate::programs::{Points, Unread, movable, movement};
use crate::run::Found;
use crate::text::{RangeRead, Unit, range_text, text_range_unit};

/// What a text step reads, before it is assembled into its answer
/// ([`Segment::assemble`]): the source's points `R`, a selection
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
    /// Either comparison's, of two places that the provider does not compare, as
    /// those of two texts.
    OutsideText,
    /// A text's with its controls and formatting, as a program reads them
    /// ([`TextThenFields`]); the calls answer such a step themselves.
    Formatted(Box<FormattedRead<R, E>>),
}

impl<R, E, S> Raw<R, E, S> {
    /// Whether it is what a step of `op`'s kind reads.
    pub(super) const fn is_of(&self, op: TextOp<'_>) -> bool {
        match op {
            TextOp::Caret(_) => matches!(self, Self::Caret(_)),
            TextOp::ReadText(_) => matches!(self, Self::ReadText(_)),
            TextOp::ReadRange(_) => matches!(self, Self::ReadRange(_)),
            TextOp::Select(_) => matches!(self, Self::Select(_)),
            TextOp::Visible(_) => matches!(self, Self::Visible(_)),
            TextOp::Move(_) => matches!(self, Self::Move(_)),
            TextOp::ComparePoints(_) => {
                matches!(self, Self::ComparePoints(_) | Self::OutsideText)
            }
            TextOp::CompareSelection(_) => {
                matches!(self, Self::CompareSelection(_) | Self::OutsideText)
            }
            TextOp::ReadTextWithFormatting(_) => matches!(self, Self::Formatted(_)),
            TextOp::Locate(_)
            | TextOp::MoveBySentence(_)
            | TextOp::FindText(_)
            | TextOp::ReadColours(_) => false,
        }
    }
}

/// What a program read of a text and then its controls and formatting
/// ([`TextThenFields`]), `E` its elements.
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

/// How the readers have a step over a text.
enum Has<'a> {
    /// It is read into a [`Raw`], of which its answer is made.
    Raw,
    /// Its text is read with its controls and formatting, which answers it by
    /// itself.
    Formatted(&'a batch::ReadTextWithFormatting),
    /// Not yet: it is refused before its subject is found.
    Nothing,
}

/// How the readers have `op`: whether any has it, not whether a program can run it.
const fn has(op: TextOp<'_>) -> Has<'_> {
    match op {
        TextOp::Caret(_)
        | TextOp::ReadText(_)
        | TextOp::ReadRange(_)
        | TextOp::Select(_)
        | TextOp::Visible(_)
        | TextOp::Move(_)
        | TextOp::ComparePoints(_)
        | TextOp::CompareSelection(_) => Has::Raw,
        TextOp::ReadTextWithFormatting(step) => Has::Formatted(step),
        // TODO(port): the sentence step (the text phase), the location step (the
        // review phase), and the search and terminal colour steps (the terminals
        // phase).
        TextOp::Locate(_)
        | TextOp::MoveBySentence(_)
        | TextOp::FindText(_)
        | TextOp::ReadColours(_) => Has::Nothing,
    }
}

/// A step a program may run, its units parsed once into those a program
/// reads and moves by.
pub(crate) enum Fused<'a> {
    Caret(&'a batch::Caret),
    ReadText {
        read: &'a batch::ReadText,
        movement: Option<Movement>,
        reading: Reading,
    },
    ReadRange(&'a batch::ReadRange),
    Select(&'a batch::Select),
    Visible(&'a batch::Visible),
    Move {
        moved: &'a batch::Move,
        movement: Movement,
    },
    ComparePoints(&'a batch::ComparePoints),
    CompareSelection(&'a batch::CompareSelection),
    Formatted {
        read: &'a batch::ReadTextWithFormatting,
        unit: TextUnit,
    },
}

/// The step a program may run, if `step` is one: with no condition, and by units
/// that a program has.
pub(crate) fn fusable(step: &Op) -> Option<Fused<'_>> {
    if !matches!(step.when(), When::Always) {
        return None;
    }
    let op = match step.part() {
        Part::Text(op) => op,
        // They run by calls.
        Part::Read(_)
        | Part::Test(_)
        | Part::IsOneOf(_)
        | Part::Activate(_)
        | Part::TakeFocus(_)
        | Part::PathFrom(_)
        | Part::UiaControllerFor(_)
        | Part::Ancestors(_)
        | Part::Subtree(_)
        | Part::Resume(_) => return None,
    };
    Some(match op {
        TextOp::Caret(caret) => Fused::Caret(caret),
        TextOp::ReadText(read) => Fused::ReadText {
            read,
            movement: match read.movement {
                Some(moved) => Some(movement(moved)?),
                None => None,
            },
            // A span's end moves by its unit, as a movement does; units are
            // read by UI Automation's.
            reading: if read.whole {
                Reading::Span(movable(read.unit)?)
            } else {
                Reading::Units(text_range_unit(read.unit)?)
            },
        },
        TextOp::ReadRange(read) => Fused::ReadRange(read),
        TextOp::Select(select) => Fused::Select(select),
        TextOp::Visible(visible) => Fused::Visible(visible),
        TextOp::Move(moved) => Fused::Move {
            moved,
            movement: movement(moved.movement)?,
        },
        TextOp::ComparePoints(compare) => Fused::ComparePoints(compare),
        TextOp::CompareSelection(compare) => Fused::CompareSelection(compare),
        TextOp::ReadTextWithFormatting(read) => Fused::Formatted {
            read,
            unit: text_range_unit(read.unit)?,
        },
        TextOp::Locate(_)
        | TextOp::MoveBySentence(_)
        | TextOp::FindText(_)
        | TextOp::ReadColours(_) => return None,
    })
}

// PERF(port): the walk kinds run by calls until they gain rows, as the old builder's walks did.
table! {
    Caret => Bound::always_fits(58, 0, 0),
    ReadText => Bound::always_fits(70, 28, MAX_UNITS),
    // Its text, as `ReadText`'s, and then its controls and formatting.
    ReadTextWithFormatting => Bound::goes_on::<TextThenFields>(70, 28, MAX_UNITS),
    ReadRange => Bound::always_fits(45, 0, 0),
    Select => Bound::always_fits(44, 0, 0),
    Visible => Bound::always_fits(39, 0, 0),
    Move => Bound::always_fits(37, 0, 0),
    ComparePoints => Bound::always_fits(25, 0, 0),
    CompareSelection => Bound::always_fits(87, 0, 0),
}

impl Fused<'_> {
    /// Its kind's row of the table.
    pub(crate) fn row(&self) -> table::Row {
        const fn of<S: table::Joins>(_: &S) -> table::Row {
            table::row::<S>()
        }
        match *self {
            Self::Caret(step) => of(step),
            Self::ReadText { read, .. } => of(read),
            Self::ReadRange(step) => of(step),
            Self::Select(step) => of(step),
            Self::Visible(step) => of(step),
            Self::Move { moved, .. } => of(moved),
            Self::ComparePoints(step) => of(step),
            Self::CompareSelection(step) => of(step),
            Self::Formatted { read, .. } => of(read),
        }
    }

    /// Its shape, or the first of its two, its points found.
    pub(crate) fn shape<A: Apis>(&self, points: &mut Points<'_, '_, A>) -> Option<Shape> {
        Some(match *self {
            Self::Caret(caret) => Shape::Caret {
                char_offset: caret.char_offset,
            },
            Self::ReadText {
                read,
                movement,
                reading,
            } => Shape::ReadText {
                at: points.spot(&read.at)?,
                movement,
                reading,
                count: read.count,
                char_offset: read.char_offset,
            },
            Self::ReadRange(read) => {
                Shape::ReadRange(points.ends((&read.start, &read.end, read.through.as_ref()))?)
            }
            Self::Select(select) => {
                Shape::Select(points.ends((&select.start, &select.end, select.through.as_ref()))?)
            }
            Self::Visible(_) => Shape::Visible,
            Self::Move { moved, movement } => Shape::Move {
                at: points.spot(&moved.at)?,
                movement,
                char_offset: moved.char_offset,
            },
            Self::ComparePoints(compare) => Shape::ComparePoints {
                point: points.spot(&compare.point)?,
                than: points.spot(&compare.than)?,
            },
            Self::CompareSelection(compare) => Shape::CompareSelection {
                before: points.before(&compare.before)?,
                after: points.selection(compare.after)?,
                whole: compare.whole,
            },
            Self::Formatted { read, unit } => Shape::ReadText {
                at: points.spot(&read.at)?,
                movement: None,
                reading: Reading::Units(unit),
                count: read.count,
                char_offset: read.char_offset,
            },
        })
    }

    /// Its second shape, for one that is two ([`TextThenFields`]), `text` what the
    /// first reads.
    pub(crate) fn fields(&self, text: Spot) -> Option<Fields> {
        match *self {
            Self::Formatted { read, .. } => Some(fields(read.into(), text)),
            Self::Caret(_)
            | Self::ReadText { .. }
            | Self::ReadRange(_)
            | Self::Select(_)
            | Self::Visible(_)
            | Self::Move { .. }
            | Self::ComparePoints(_)
            | Self::CompareSelection(_) => None,
        }
    }
}

/// Which point of an earlier step's read a point names.
pub(crate) const fn point_of(point: PointOf) -> Of {
    match point {
        PointOf::Caret => Of::Caret,
        PointOf::SelectionStart => Of::SelectionStart,
        PointOf::SelectionEnd => Of::SelectionEnd,
        PointOf::ChunkStart => Of::ChunkStart,
        PointOf::ChunkEnd => Of::ChunkEnd,
        PointOf::VisibleStart => Of::VisibleStart,
        PointOf::VisibleEnd => Of::VisibleEnd,
        PointOf::Moved => Of::Moved,
    }
}

/// What a step read, `began` being when its program was sent.
///
/// # Errors
///
/// [`Unread`] when its registers are no read of it.
pub(crate) fn parse<A: Apis>(
    read: StepRead<A::Range, A::Element>,
    began: Time,
) -> Decoded<Raw<A::Range, A::Element>> {
    Ok(match read {
        StepRead::Caret(caret) => Raw::Caret(read_caret(caret)?),
        StepRead::ReadText(text) => Raw::ReadText(read_text::<A>(text)?),
        StepRead::ReadRange(text) => Raw::ReadRange(RangeRead::of(&utf16(text)?)),
        StepRead::Select => Raw::Select(began),
        StepRead::Visible(VisibleAnswer {
            start,
            end,
            from_top,
            text,
        }) => Raw::Visible(VisibleRead {
            start: range(start)?,
            end: range(end)?,
            at_text_start: from_top? == 0,
            text: range_text(&utf16(text)?).0,
        }),
        StepRead::Move(MoveAnswer {
            from,
            to,
            moved,
            before,
        }) => Raw::Move(MoveRead {
            from: range(from)?,
            to: range(to)?,
            moved: moved?,
            char_offset: counted(before)?,
        }),
        StepRead::ComparePoints(order) => Raw::ComparePoints(order?.cmp(&0)),
        StepRead::CompareSelection(compared) => Raw::CompareSelection(read_difference(compared)?),
        StepRead::Uncompared(code) => {
            let error = Platform::<A>::failed(code?.get());
            if !outside(error) {
                return Err(Unread::Uncompared(error));
            }
            Raw::OutsideText
        }
        // The plan has it after its text, which takes it ([`read::with_fields`]).
        StepRead::Fields(_)
        // Of a program of their own, which answers no step.
        | StepRead::ReadOnly(_)
        | StepRead::Selected(_) => return Err(Unread::NoList),
    })
}

/// What calls read of a comparison, `raw` of it: a refusal of its places is read
/// as a program reads it.
fn of_one_text<T, R, E, S>(
    read: Answered<T>,
    raw: impl FnOnce(T) -> Raw<R, E, S>,
) -> Answered<Raw<R, E, S>> {
    match read {
        Ok(read) => Ok(raw(read)),
        Err(OUTSIDE_TEXT) => Ok(Raw::OutsideText),
        Err(why) => Err(why),
    }
}

/// A read is of another step's kind, a defect: the calls read each step's own kind,
/// and a program's reads are parsed against their steps first.
fn of_another_kind(op: TextOp<'_>) -> Unassembled {
    log::defect!(Category::Uia, kind = ?op.kind(),
        "a text step's read is of another step's kind");
    Unassembled::Failed(Failure::Defect)
}

impl<P: Apis> Segment<'_, P> {
    /// Answers a step over a text by calls, or by window messages for an edit
    /// control's.
    pub(super) fn text_step(
        &mut self,
        platform: &mut Platform<P>,
        op: TextOp<'_>,
        found: &mut Found,
    ) -> Answered<Done> {
        match has(op) {
            Has::Raw => {}
            Has::Formatted(step) => {
                let node = self.one(platform, op.subject())?;
                let read = self.read_formatted(platform, &node, step, found)?;
                return Ok(Done::ReadTextWithFormatting(read));
            }
            Has::Nothing => return Err(UNSUPPORTED),
        }
        let node = self.one(platform, op.subject())?;
        if crate::edit::answers(platform, &node)? {
            let raw = self.gather_edit(platform, &node, op)?;
            return Ok(self.assemble::<EditPlaces, _>(op, node.window, raw, found)?);
        }
        let raw = self.gather_uia(platform, &node, op)?;
        Ok(self.assemble::<UiaPlaces, _>(op, node.window, raw, found)?)
    }

    /// Reads by calls what a step needs of a UI Automation text, for one that is
    /// read into a [`Raw`].
    pub(super) fn gather(
        &mut self,
        platform: &mut Platform<P>,
        step: &Op,
    ) -> Answered<Raw<P::Range, P::Element>> {
        let Part::Text(op) = step.part() else {
            return Err(UNSUPPORTED);
        };
        match has(op) {
            Has::Raw => {
                let node = self.one(platform, op.subject())?;
                self.gather_uia(platform, &node, op)
            }
            Has::Formatted(_) | Has::Nothing => Err(UNSUPPORTED),
        }
    }

    /// Answers a step of two shapes ([`TextThenFields`]) from what a program read of
    /// both.
    pub(super) fn answer_with_fields(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        op: TextOp<'_>,
        read: FormattedRead<P::Range, P::Element>,
        found: &mut Found,
    ) -> Answered<Done> {
        match has(op) {
            Has::Formatted(step) => {
                let read = self.formatted_by_program(platform, node, step, read, found)?;
                Ok(Done::ReadTextWithFormatting(read))
            }
            Has::Raw | Has::Nothing => Err(of_another_kind(op).into()),
        }
    }

    /// Reads by calls what a text step needs of `node`'s UI Automation
    /// text.
    fn gather_uia(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        op: TextOp<'_>,
    ) -> Answered<Raw<P::Range, P::Element>> {
        Ok(match op {
            TextOp::Caret(step) => Raw::Caret(Self::caret(platform, node, step.char_offset)?),
            TextOp::ReadText(step) => {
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
            TextOp::ReadRange(step) => {
                let ends = (&step.start, &step.end, step.through.as_ref());
                let range = self.range(platform, node, ends)?;
                Raw::ReadRange(text_of(platform, node)?.range_read(&range)?)
            }
            TextOp::Select(step) => {
                let ends = (&step.start, &step.end, step.through.as_ref());
                let range = self.range(platform, node, ends)?;
                let began = platform.now().map_err(Into::into)?;
                // A refused select is the call's failure, as NVDA's
                // `updateSelection` lets UI Automation's error rise
                // (`NVDAObjects/UIA/__init__.py` 1133 to 1134).
                platform.select(&range)?;
                Raw::Select(began)
            }
            TextOp::Visible(_) => Raw::Visible(Self::visible(platform, node)?),
            TextOp::Move(step) => {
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
            TextOp::ComparePoints(step) => of_one_text(
                self.compare(platform, node, (&step.point, &step.than)),
                Raw::ComparePoints,
            )?,
            TextOp::CompareSelection(step) => {
                let new = self.range_after(step.after)?;
                let old = self.range_before(&step.before)?;
                of_one_text(
                    Self::compared(platform, node, (&new, &old), step.whole),
                    Raw::CompareSelection,
                )?
            }
            // [`has`] refused the rest, but for a text read with its controls, which
            // answers by itself.
            TextOp::ReadTextWithFormatting(_)
            | TextOp::Locate(_)
            | TextOp::MoveBySentence(_)
            | TextOp::FindText(_)
            | TextOp::ReadColours(_) => return Err(UNSUPPORTED),
        })
    }

    /// Reads by window messages what a text step needs of an edit control's text.
    pub(super) fn edit_raw(
        &mut self,
        text: &mut EditText<'_, P>,
        op: TextOp<'_>,
    ) -> Answered<Raw<u32, Infallible, ()>> {
        Ok(match op {
            TextOp::Caret(step) => {
                // `POSITION_CARET` is the selection's start
                // (`NVDAObjects/window/edit.py` 463 to 464).
                let selection = text.selection()?;
                let caret = selection.start;
                let ends =
                    (selection.start != selection.end).then_some((selection.end, caret == 0));
                Raw::Caret(Some(CaretRead {
                    selection: (),
                    caret,
                    char_offset: step
                        .char_offset
                        .then(|| text.char_offset(caret))
                        .transpose()?,
                    ends,
                }))
            }
            TextOp::ReadText(step) => {
                // TODO(port): a move before the read, several units and a
                // span, which no job asks of an edit control yet (the review
                // commands' build).
                if step.movement.is_some() || step.whole || step.count > 1 {
                    return Err(UNSUPPORTED);
                }
                let at = self.edit_point(text, &step.at)?;
                let (start, end) = unit_offsets(text, step.unit, at)?;
                let units = text.range(start, end)?;
                let before = text.range(start, at)?;
                let unit = Unit::read(start, start, &units).at_offset(&before);
                Raw::ReadText(TextRead {
                    units: vec![unit],
                    end,
                    moved: 0,
                    char_offset: step
                        .char_offset
                        .then(|| text.char_offset(start))
                        .transpose()?,
                })
            }
            TextOp::ReadRange(step) => {
                let ends = (&step.start, &step.end, step.through.as_ref());
                let (from, to) = self.edit_range(text, ends)?;
                Raw::ReadRange(RangeRead::of(&text.range(from, to)?))
            }
            TextOp::ComparePoints(step) => {
                Raw::ComparePoints(self.edit_order(text, (&step.point, &step.than))?)
            }
            TextOp::CompareSelection(step) => {
                let held = |id: Id| self.arena.edit_selection(id).map_err(missed);
                let new = held(self.kept_selection(step.after)?)?;
                let old = held(match &step.before {
                    Before::Baseline(baseline) => baseline.id(),
                    Before::SelectionOf(place) => self.kept_selection(*place)?,
                })?;
                Raw::CompareSelection(edit_difference(text, new, old, step.whole)?)
            }
            // TODO(port): moving a point and selecting, the review commands'
            // build; sentences and formatting, the text phase; locations, the
            // review phase; search and colours, the terminals phase.
            TextOp::Move(_)
            | TextOp::Select(_)
            | TextOp::Visible(_)
            | TextOp::ReadTextWithFormatting(_)
            | TextOp::Locate(_)
            | TextOp::MoveBySentence(_)
            | TextOp::FindText(_)
            | TextOp::ReadColours(_) => return Err(UNSUPPORTED),
        })
    }

    /// A text step's answer from what it read of the text of a node in
    /// `window`, the points it names kept in the arena: one assembly for a
    /// step, whatever read it. A read of another step's kind fails it.
    pub(super) fn assemble<K: Places<P>, E>(
        &mut self,
        op: TextOp<'_>,
        window: NodeWindow,
        raw: Raw<K::Point, E, K::Selection>,
        found: &mut Found,
    ) -> Result<Done, Unassembled> {
        Ok(match op {
            TextOp::Caret(_) => {
                let Raw::Caret(read) = raw else {
                    return Err(of_another_kind(op));
                };
                let read = read.ok_or(Unassembled::NotThere(Missing::Object))?;
                Done::Caret(self.caret_at::<K>(window, read, found))
            }
            TextOp::ReadText(step) => {
                let Raw::ReadText(read) = raw else {
                    return Err(of_another_kind(op));
                };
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
                let moved = step.movement.map_or(read.moved, |movement| {
                    signed_move(movement.count, read.moved)
                });
                Done::ReadText(ReaderChunks {
                    moved,
                    chunks,
                    padded,
                    char_offset: read.char_offset,
                })
            }
            TextOp::ReadRange(step) => {
                let Raw::ReadRange(RangeRead {
                    text,
                    truncated,
                    characters,
                }) = raw
                else {
                    return Err(of_another_kind(op));
                };
                Done::ReadRange(if step.trim {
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
                })
            }
            TextOp::Select(_) => {
                let Raw::Select(began) = raw else {
                    return Err(of_another_kind(op));
                };
                Done::Select(began)
            }
            TextOp::Visible(_) => {
                let Raw::Visible(read) = raw else {
                    return Err(of_another_kind(op));
                };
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
            TextOp::Move(step) => {
                let Raw::Move(read) = raw else {
                    return Err(of_another_kind(op));
                };
                let (_, from) = self.anchor(window.clone(), place::<P, K>(read.from));
                let (id, to) = self.anchor(window, place::<P, K>(read.to));
                found.points.push((PointOf::Moved, id));
                found.holds = read.moved != 0;
                Done::Move(ReaderMoved {
                    moved: signed_move(step.movement.count, read.moved),
                    from,
                    to,
                    char_offset: read.char_offset,
                })
            }
            TextOp::ComparePoints(_) => {
                if let Raw::OutsideText = raw {
                    return Err(Unassembled::OutsideText);
                }
                let Raw::ComparePoints(order) = raw else {
                    return Err(of_another_kind(op));
                };
                Done::ComparePoints(order_of(order))
            }
            TextOp::CompareSelection(_) => {
                if let Raw::OutsideText = raw {
                    return Err(Unassembled::OutsideText);
                }
                let Raw::CompareSelection(difference) = raw else {
                    return Err(of_another_kind(op));
                };
                Done::CompareSelection(difference)
            }
            // [`has`] refused the rest, but for a text read with its controls, whose
            // read [`Self::answer_with_fields`] answers.
            TextOp::ReadTextWithFormatting(_)
            | TextOp::Locate(_)
            | TextOp::MoveBySentence(_)
            | TextOp::FindText(_)
            | TextOp::ReadColours(_) => return Err(of_another_kind(op)),
        })
    }
}

/// How far a move asked to go `count` units went, signed as it was asked: some
/// providers answer a backward move with a positive count, which NVDA corrects
/// (`UIATextInfo.move`, `NVDAObjects/UIA/__init__.py` 1068 to 1092).
const fn signed_move(count: i32, moved: i32) -> i32 {
    if count < 0 && moved > 0 {
        moved.saturating_neg()
    } else {
        moved
    }
}
