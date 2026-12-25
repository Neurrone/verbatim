//! A remote program's typed call: the program as
//! its typed steps, never its bytecode, and its answer as each register's
//! value read raw, or its failure as its kind with its code.
//!
//! Which steps run as one program is the readers' logic's choice; building
//! the program from these steps and reading its registers is the live API's
//! one call; what the values mean is the logic's again.

use std::cell::RefCell;
use std::convert::Infallible;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::uia::{TextUnit, UiaAttributeId, UiaObjects, UiaPropertyId};
use super::{Recorded, Records, Replays, Shape as ApiShape, ShapeIn, Wire, Writes};
use crate::blob::Hash;
use crate::object::ObjectId;
use crate::raw::Raw;
use crate::utf16::Utf16;

/// Where a step's point is, for its program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spot {
    /// The text's start.
    Start,
    /// The text's end.
    End,
    /// A range the program imports, by its place among the imported
    /// ranges.
    Imported(usize),
    /// A point an earlier step of the program reads, by that step's place
    /// in the program.
    Step(usize, Of),
}

/// Which point of an earlier step's read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Of {
    /// A `Caret`'s caret.
    Caret,
    /// A `Caret`'s selection start.
    SelectionStart,
    /// A `Caret`'s selection end.
    SelectionEnd,
    /// A `Caret`'s selection, its two ends one range.
    Selection,
    /// The start of a `ReadText`'s first unit.
    ChunkStart,
    /// The end of a `ReadText`'s first unit.
    ChunkEnd,
    /// All of a `ReadText`'s first unit.
    Chunk,
    /// The start of what a `Visible` read.
    VisibleStart,
    /// Its end.
    VisibleEnd,
    /// Where a `Move` landed.
    Moved,
}

impl Of {
    /// Whether a step of `shape` reads it.
    #[must_use]
    pub const fn read_by(self, shape: &Shape) -> bool {
        matches!(
            (self, shape),
            (
                Self::Caret | Self::SelectionStart | Self::SelectionEnd | Self::Selection,
                Shape::Caret { .. }
            ) | (
                Self::ChunkStart | Self::ChunkEnd | Self::Chunk,
                Shape::ReadText { .. }
            ) | (Self::VisibleStart | Self::VisibleEnd, Shape::Visible)
                | (Self::Moved, Shape::Move { .. })
        )
    }
}

/// A movement by units, positive forward.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Movement {
    /// The unit: one of UI Automation's, the document among them.
    pub unit: TextUnit,
    /// How many, and which way.
    pub count: i32,
}

/// The two ends of a range, and the points past the characters at them
/// when it runs through the character at its later end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Ends {
    /// Its start.
    pub start: Spot,
    /// Its end.
    pub end: Spot,
    /// Just past the characters at the start and at the end.
    pub through: Option<(Spot, Spot)>,
}

impl Ends {
    /// Its points.
    pub fn spots(&self) -> impl Iterator<Item = Spot> {
        let through = self
            .through
            .into_iter()
            .flat_map(|(start, end)| [start, end]);
        [self.start, self.end].into_iter().chain(through)
    }
}

/// How a `ReadText` reads its units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reading {
    /// As one span, its end moved by this unit.
    Span(TextUnit),
    /// One by one, by this unit, never the document.
    Units(TextUnit),
}

/// A range whose children a `Fields` was reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FieldsFrame<R> {
    /// It.
    pub range: R,
    /// The place of its next child.
    pub next: u32,
    /// How many children it has: another number means another list, in which
    /// `next` says nothing.
    pub size: u32,
}

/// Where a `Fields` stopped: what the next one goes on with, so that the two
/// make the list that one would.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FieldsPlace<R> {
    /// A range whose end is where the text is read to.
    pub reached: R,
    /// The runtime id of each control open there, outermost first, empty for
    /// one that has gone.
    pub open: Vec<Vec<i32>>,
    /// The ranges it was reading: the unit's, then that of each of the
    /// innermost controls open, but for those around the unit.
    pub frames: Vec<FieldsFrame<R>>,
}

/// Where a `Fields` begins.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldsFrom {
    /// At the start of this range.
    Start(Spot),
    /// Where another stopped.
    Stopped(FieldsPlace<Spot>),
}

impl FieldsFrom {
    fn spots(&self) -> Vec<Spot> {
        match self {
            Self::Start(range) => vec![*range],
            Self::Stopped(place) => std::iter::once(place.reached)
                .chain(place.frames.iter().map(|frame| frame.range))
                .collect(),
        }
    }
}

/// The read of a range with its controls and formatting.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Fields {
    /// Where it begins.
    pub from: FieldsFrom,
    /// The properties each control's element is answered with in its cache.
    pub properties: Vec<UiaPropertyId>,
    /// The properties each header of a control that is a cell is answered with in
    /// its cache, none where no header is read.
    pub headers: Vec<UiaPropertyId>,
    /// The attributes read of each run of text.
    pub attributes: Vec<UiaAttributeId>,
    /// The most instructions it executes: it stops before.
    pub lent: u32,
}

/// One step as its program reads it, or a part of one: `ReadTextWithFormatting`
/// is a `ReadText` and, for a unit or what is left of one, a `Fields`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// `Caret`.
    Caret {
        /// Whether the characters before the caret are counted.
        char_offset: bool,
    },
    /// `ReadText`.
    ReadText {
        /// Where.
        at: Spot,
        /// The movement before the read.
        movement: Option<Movement>,
        /// How its units are read.
        reading: Reading,
        /// How many.
        count: u16,
        /// Whether the characters before the first unit are counted.
        char_offset: bool,
    },
    /// `ReadRange`.
    ReadRange(Ends),
    /// `Select`.
    Select(Ends),
    /// `Visible`.
    Visible,
    /// `Move`.
    Move {
        /// From where.
        at: Spot,
        /// How far.
        movement: Movement,
        /// Whether the characters before where it lands are counted.
        char_offset: bool,
    },
    /// `ComparePoints`.
    ComparePoints {
        /// The point.
        point: Spot,
        /// The one it is compared with.
        than: Spot,
    },
    /// `CompareSelection`.
    CompareSelection {
        /// The whole range of the selection held before.
        before: Spot,
        /// The whole range of the one read since.
        after: Spot,
        /// Whether the whole of the one read since is read too.
        whole: bool,
    },
    /// A range's controls and formatting.
    Fields(Fields),
    /// Whether the document of the element's own text is read-only, by a program
    /// of its own.
    ReadOnly,
    /// The name of the element's first selected item, by a program of its own.
    Selected,
}

impl Shape {
    /// Its points.
    #[must_use]
    pub fn spots(&self) -> Vec<Spot> {
        match self {
            Self::Caret { .. } | Self::Visible | Self::ReadOnly | Self::Selected => Vec::new(),
            Self::ReadText { at, .. } | Self::Move { at, .. } => vec![*at],
            Self::ReadRange(ends) | Self::Select(ends) => ends.spots().collect(),
            Self::ComparePoints { point, than } => vec![*point, *than],
            Self::CompareSelection { before, after, .. } => vec![*before, *after],
            Self::Fields(fields) => fields.from.spots(),
        }
    }

    /// How many units it reads one by one, for its worst case.
    #[must_use]
    pub fn units(&self) -> u32 {
        match self {
            Self::ReadText {
                count,
                reading: Reading::Units(_),
                ..
            } => u32::from(*count),
            Self::Caret { .. }
            | Self::ReadText { .. }
            | Self::ReadRange(_)
            | Self::Select(_)
            | Self::Visible
            | Self::Move { .. }
            | Self::ComparePoints { .. }
            | Self::CompareSelection { .. }
            | Self::Fields(_)
            | Self::ReadOnly
            | Self::Selected => 0,
        }
    }
}

/// A program's steps, each by its shape, in order: what the live API builds
/// a program from, and the key it keeps a built program by. Every point a
/// step takes of an earlier step's read names a step before it that reads
/// that point, as [`Shapes::push`] checks; the ranges it imports are
/// numbered outside it, as they are found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Shapes(Vec<Shape>);

impl Shapes {
    /// None yet.
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Takes `shape` as the next step, or gives it back when one of its
    /// points names no step before it, or a point that step does not read.
    ///
    /// # Errors
    ///
    /// `shape`, not taken.
    pub fn push(&mut self, shape: Shape) -> Result<(), Box<Shape>> {
        let read = |spot| match spot {
            Spot::Step(step, of) => self.0.get(step).is_some_and(|before| of.read_by(before)),
            Spot::Start | Spot::End | Spot::Imported(_) => true,
        };
        if shape.spots().into_iter().all(read) {
            self.0.push(shape);
            Ok(())
        } else {
            Err(Box::new(shape))
        }
    }

    /// Lends each `Fields` `instructions`, which a program knows once it is
    /// whole.
    pub fn lend(&mut self, instructions: u32) {
        for shape in &mut self.0 {
            if let Shape::Fields(fields) = shape {
                fields.lent = instructions;
            }
        }
    }

    /// Whether a program of it may run again: one that goes on where another
    /// stopped holds that place, which is met once.
    #[must_use]
    pub fn recur(&self) -> bool {
        !self.0.iter().any(|shape| {
            matches!(shape, Shape::Fields(fields) if matches!(fields.from, FieldsFrom::Stopped(_)))
        })
    }

    /// Whether it asks one thing of an element, which may have no text.
    #[must_use]
    pub fn alone(&self) -> bool {
        matches!(self.0.as_slice(), [Shape::ReadOnly | Shape::Selected])
    }

    /// Whether one of its steps selects, which its run does in the
    /// application.
    #[must_use]
    pub fn selects(&self) -> bool {
        self.0.iter().any(|shape| matches!(shape, Shape::Select(_)))
    }

    /// Its steps' shapes, in order.
    pub fn iter(&self) -> std::slice::Iter<'_, Shape> {
        self.0.iter()
    }

    /// How many steps.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether it has no step.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<'a> IntoIterator for &'a Shapes {
    type Item = &'a Shape;
    type IntoIter = std::slice::Iter<'a, Shape>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// Why a program, or a read of one of its registers, gave no answer: the
/// kind, each with its code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramFailure {
    /// Windows could not create a remote operation: the API is missing.
    Unavailable(i32),
    /// An element or range could not be imported: a client-side proxy,
    /// which has no provider process to run in.
    Import(i32),
    /// The call to run the program failed before any status came back.
    Execute(i32),
    /// A UI Automation call about its result failed.
    Uia(i32),
    /// A register's value is not of its register's type.
    ResultType {
        /// The register.
        operand: u32,
        /// The conversion's code.
        code: i32,
    },
    /// The provider does not support this instruction, by its opcode.
    Unsupported(i32),
    /// The run produced no value for this register.
    MissingResult(u32),
    /// The program ran and stopped with a failure status.
    Failed {
        /// The status.
        status: i32,
        /// The failing instruction's `HRESULT`.
        extended_error: i32,
        /// That instruction's place in the program, when reported.
        instruction: Option<u32>,
        /// Its opcode.
        opcode: Option<i32>,
    },
}

impl ProgramFailure {
    /// The code behind it, where there is one.
    #[must_use]
    pub const fn code(self) -> Option<i32> {
        match self {
            Self::Unavailable(code)
            | Self::Import(code)
            | Self::Execute(code)
            | Self::Uia(code)
            | Self::ResultType { code, .. }
            | Self::Failed {
                extended_error: code,
                ..
            } => Some(code),
            Self::Unsupported(_) | Self::MissingResult(_) => None,
        }
    }
}

impl fmt::Display for ProgramFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let hex = |code: &i32| format!("{:#010x}", code.cast_unsigned());
        match self {
            Self::Unavailable(code) => {
                write!(f, "remote operations are unavailable: {}", hex(code))
            }
            Self::Import(code) => {
                write!(f, "importing into a remote operation failed: {}", hex(code))
            }
            Self::Execute(code) => write!(f, "running a remote operation failed: {}", hex(code)),
            Self::Uia(code) => write!(f, "a UIA call about the result failed: {}", hex(code)),
            Self::ResultType { operand, code } => write!(
                f,
                "remote operation result {operand} has another type: {}",
                hex(code)
            ),
            Self::Unsupported(opcode) => {
                write!(f, "the provider does not support instruction {opcode:#x}")
            }
            Self::MissingResult(operand) => {
                write!(f, "remote operation result {operand} is missing")
            }
            Self::Failed {
                status,
                extended_error,
                instruction,
                opcode,
            } => {
                write!(f, "remote operation ended with status {status}")?;
                if let Some(index) = instruction {
                    write!(f, " at instruction {index}")?;
                }
                if let Some(opcode) = opcode {
                    write!(f, " (opcode {opcode:#x})")?;
                }
                write!(f, ", extended error {}", hex(extended_error))
            }
        }
    }
}

/// A register's value, or why it has none.
pub type Got<T> = Result<T, ProgramFailure>;

/// A string register's value: UTF-16 as the provider gave it, or none for
/// a null, which a provider may give for an empty string.
pub type Text = Option<Utf16>;

/// What a program answered: each of its steps' registers, read raw, with
/// ranges `R` and elements `E`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgramAnswer<R, E = R> {
    /// Whether the element has a text: every step's registers mean
    /// something only when it does.
    pub text: Got<bool>,
    /// Each step's, in the program's order.
    pub steps: Vec<StepAnswer<R, E>>,
}

/// One step's registers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StepAnswer<R, E = R> {
    /// Whether it ran, for a step that runs only once the earlier steps
    /// whose points it starts from found them; none for one that always
    /// runs.
    pub ran: Option<Got<bool>>,
    /// What it read.
    pub read: StepRead<R, E>,
}

/// What one step's program read, by its kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepRead<R, E = R> {
    /// A `Caret`'s.
    Caret(CaretAnswer<R>),
    /// A `ReadText`'s.
    ReadText(TextAnswer<R>),
    /// A `ReadRange`'s: the range's text, read past its limit.
    ReadRange(Got<Text>),
    /// A `Select`'s: nothing but that it ran.
    Select,
    /// A `Visible`'s.
    Visible(VisibleAnswer<R>),
    /// A `Move`'s.
    Move(MoveAnswer<R>),
    /// A `ComparePoints`'s: how the first point's start compares.
    ComparePoints(Got<i32>),
    /// A `CompareSelection`'s.
    CompareSelection(SelectionAnswer),
    /// A `Fields`'s.
    Fields(FieldsAnswer<R, E>),
    /// A `ReadOnly`'s.
    ReadOnly(Got<ReadOnly>),
    /// A `Selected`'s: the name as [`Beside::selected`] has it, or the code that
    /// its read failed with.
    Selected(Got<Result<Raw, i32>>),
}

/// A `Fields`'s registers: what was read of a range, in reading order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldsAnswer<R, E = R> {
    /// How the read ended.
    pub ended: Got<FieldsEnd>,
    /// The pieces.
    pub pieces: Got<Vec<FieldPiece>>,
    /// The element of each piece that starts a control, with its cache; none
    /// for one that has gone.
    pub elements: Got<Vec<Option<E>>>,
    /// Whether each of them is in a text whose document is read-only, as far as
    /// the program asked it.
    pub read_only: Got<Vec<ReadOnly>>,
    /// What each of them says by other elements, as far as the program asked it.
    pub beside: Got<Vec<Beside<E>>>,
    /// Each run of text.
    pub texts: Got<Vec<Text>>,
    /// Each run's formatting: the value of each attribute asked, or the code
    /// their read failed with.
    pub formats: Got<Vec<Result<Vec<Raw>, i32>>>,
    /// Where the text is read to: the end of this range.
    pub reached: RangeGot<R>,
    /// The ranges it was reading when it ended with no more room, outermost
    /// first.
    pub frames: Got<Vec<FieldsFrame<R>>>,
}

/// Whether the document of an element's own text is read-only, or the code that
/// its read failed with. None where nothing was asked: its value says whether it
/// is, or it has no text.
pub type ReadOnly = Option<Result<bool, i32>>;

/// What a control says by other elements. None is what the program did not read:
/// there is nothing to read, it had no room left, or a read failed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Beside<E> {
    /// The name of the first item selected in a combo box with no `Value`
    /// pattern, no text where none is selected.
    pub selected: Option<Raw>,
    /// A cell's row headers, but the cell itself.
    pub rows: Option<Vec<Header<E>>>,
    /// Its column headers.
    pub columns: Option<Vec<Header<E>>>,
}

impl<E> Beside<E> {
    /// Nothing read.
    pub const NONE: Self = Self {
        selected: None,
        rows: None,
        columns: None,
    };

    fn map<'e, T, X>(
        &'e self,
        mut element: impl FnMut(&'e E) -> Result<T, X>,
    ) -> Result<Beside<T>, X> {
        let mut headers = |headers: &'e Option<Vec<Header<E>>>| {
            let mapped = headers.as_ref().map(|headers| {
                let each = headers.iter().map(|header| {
                    Ok(Header {
                        element: element(&header.element)?,
                        text: header.text.clone(),
                    })
                });
                each.collect()
            });
            mapped.transpose()
        };
        Ok(Beside {
            selected: self.selected.clone(),
            rows: headers(&self.rows)?,
            columns: headers(&self.columns)?,
        })
    }
}

/// A cell's header.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header<E> {
    /// Its element, with its cache.
    pub element: E,
    /// Its text pattern's whole text, none for one with no such pattern.
    pub text: Text,
}

/// How a `Fields` ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldsEnd {
    /// It read the range to its end.
    Whole,
    /// It had no room for more: another can go on.
    NoRoom,
    /// A control gives no runtime id, by which a program knows one.
    NoRuntimeId,
    /// It had no room for the controls around the range.
    TooDeep,
}

/// One piece of what a `Fields` read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldPiece {
    /// A run of text.
    Run,
    /// A control starts.
    Start {
        /// It had started before the range.
        earlier: bool,
        /// It has no child but itself.
        leaf: bool,
        /// Its range is empty.
        empty: bool,
        /// It goes on past the range.
        later: bool,
    },
    /// The innermost control open ends. Those around the range, which the read
    /// begins with, end with it, and nothing says so.
    End,
}

/// A range register's value: a range, or none for a null.
pub type RangeGot<R> = Got<Option<R>>;

/// A `Caret`'s registers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaretAnswer<R> {
    /// Whether the provider gave a selection.
    pub has: Got<bool>,
    /// The selection.
    pub range: RangeGot<R>,
    /// Its start.
    pub caret: RangeGot<R>,
    /// Whether it is empty.
    pub empty: Got<bool>,
    /// For a selection that is not empty, its end.
    pub end: RangeGot<R>,
    /// How the caret compares with the text's start.
    pub from_top: Got<i32>,
    /// The text before the caret, when the step counts it.
    pub before: Option<Got<Text>>,
}

/// One unit's registers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UnitAnswer<R> {
    /// Its start.
    pub start: RangeGot<R>,
    /// The whole of it.
    pub range: RangeGot<R>,
    /// Its text, read past the limit.
    pub text: Got<Text>,
    /// The text from its start to the point it was read at, for a unit
    /// read at a point.
    pub before: Option<Got<Text>>,
}

/// A `ReadText`'s registers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextAnswer<R> {
    /// How far the point moved before the read.
    pub moved: Got<i32>,
    /// The first unit.
    pub first: UnitAnswer<R>,
    /// The units after the first.
    pub rest: Vec<UnitAnswer<R>>,
    /// For each unit after the first, whether it was found.
    pub found: Vec<Got<bool>>,
    /// For each unit but the last, whether no unit came after it.
    pub ended: Vec<Got<bool>>,
    /// For a span, how far its end moved, and how far it was asked to,
    /// which is more at the text's end.
    pub span: Option<(Got<i32>, i32)>,
    /// The first unit's end.
    pub end: RangeGot<R>,
    /// The text before the first unit, when the step counts it.
    pub before: Option<Got<Text>>,
}

/// A `Visible`'s registers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VisibleAnswer<R> {
    /// The start of what is shown.
    pub start: RangeGot<R>,
    /// Its end.
    pub end: RangeGot<R>,
    /// How its start compares with the text's.
    pub from_top: Got<i32>,
    /// Its text, read past the limit.
    pub text: Got<Text>,
}

/// A `Move`'s registers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MoveAnswer<R> {
    /// The point it moved from.
    pub from: RangeGot<R>,
    /// The point it moved to.
    pub to: RangeGot<R>,
    /// How many units it went.
    pub moved: Got<i32>,
    /// The text before where it landed, when the step counts it.
    pub before: Option<Got<Text>>,
}

/// A `CompareSelection`'s registers. All but the first two mean something
/// only when one of those is not zero: an end moved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SelectionAnswer {
    /// How the new start compares with the old one.
    pub start: Got<i32>,
    /// How the new end compares with the old one.
    pub end: Got<i32>,
    /// How the new end compares with the new start: zero when nothing is
    /// selected.
    pub new_length: Got<i32>,
    /// How the old end compares with the old start, as it is now.
    pub old_length: Got<i32>,
    /// How the new start compares with the old end.
    pub start_to_end: Got<i32>,
    /// How the new end compares with the old start.
    pub end_to_start: Got<i32>,
    /// The new selection's text, where the whole of it is a changed part or
    /// was asked for.
    pub new: Got<Text>,
    /// The old selection's, where the whole of it is a changed part.
    pub old: Got<Text>,
    /// The text between the two starts, where that is a changed part.
    pub start_part: Got<Text>,
    /// The text between the two ends, where that is one.
    pub end_part: Got<Text>,
    /// Whether the whole of the new selection was asked for.
    pub whole: bool,
}

/// Each range of an answer through `f` and each element through `g`,
/// stopping at the first error.
struct Through<'f, F, G>(&'f mut F, &'f mut G);

impl<'a, F, G> Through<'_, F, G> {
    fn range<R: 'a, S, X>(&mut self, got: &'a RangeGot<R>) -> Result<RangeGot<S>, X>
    where
        F: FnMut(&'a R) -> Result<S, X>,
    {
        Ok(match got {
            Ok(Some(range)) => Ok(Some((self.0)(range)?)),
            Ok(None) => Ok(None),
            Err(failure) => Err(*failure),
        })
    }

    fn unit<R: 'a, S, X>(&mut self, unit: &'a UnitAnswer<R>) -> Result<UnitAnswer<S>, X>
    where
        F: FnMut(&'a R) -> Result<S, X>,
    {
        Ok(UnitAnswer {
            start: self.range(&unit.start)?,
            range: self.range(&unit.range)?,
            text: unit.text.clone(),
            before: unit.before.clone(),
        })
    }

    fn fields<R: 'a, S, E: 'a, T, X>(
        &mut self,
        fields: &'a FieldsAnswer<R, E>,
    ) -> Result<FieldsAnswer<S, T>, X>
    where
        F: FnMut(&'a R) -> Result<S, X>,
        G: FnMut(&'a E) -> Result<T, X>,
    {
        let elements = match &fields.elements {
            Ok(elements) => Ok(elements
                .iter()
                .map(|element| element.as_ref().map(&mut *self.1).transpose())
                .collect::<Result<_, X>>()?),
            Err(failure) => Err(*failure),
        };
        Ok(FieldsAnswer {
            ended: fields.ended,
            pieces: fields.pieces.clone(),
            elements,
            read_only: fields.read_only.clone(),
            beside: match &fields.beside {
                Ok(all) => Ok(all
                    .iter()
                    .map(|beside| beside.map(|element| (self.1)(element)))
                    .collect::<Result<_, X>>()?),
                Err(failure) => Err(*failure),
            },
            texts: fields.texts.clone(),
            formats: fields.formats.clone(),
            reached: self.range(&fields.reached)?,
            frames: match &fields.frames {
                Ok(frames) => Ok(frames
                    .iter()
                    .map(|frame| {
                        Ok(FieldsFrame {
                            range: (self.0)(&frame.range)?,
                            next: frame.next,
                            size: frame.size,
                        })
                    })
                    .collect::<Result<_, X>>()?),
                Err(failure) => Err(*failure),
            },
        })
    }

    fn read<R: 'a, S, E: 'a, T, X>(&mut self, read: &'a StepRead<R, E>) -> Result<StepRead<S, T>, X>
    where
        F: FnMut(&'a R) -> Result<S, X>,
        G: FnMut(&'a E) -> Result<T, X>,
    {
        Ok(match read {
            StepRead::Caret(caret) => StepRead::Caret(CaretAnswer {
                has: caret.has,
                range: self.range(&caret.range)?,
                caret: self.range(&caret.caret)?,
                empty: caret.empty,
                end: self.range(&caret.end)?,
                from_top: caret.from_top,
                before: caret.before.clone(),
            }),
            StepRead::ReadText(text) => StepRead::ReadText(TextAnswer {
                moved: text.moved,
                first: self.unit(&text.first)?,
                rest: text
                    .rest
                    .iter()
                    .map(|unit| self.unit(unit))
                    .collect::<Result<_, X>>()?,
                found: text.found.clone(),
                ended: text.ended.clone(),
                span: text.span,
                end: self.range(&text.end)?,
                before: text.before.clone(),
            }),
            StepRead::ReadRange(text) => StepRead::ReadRange(text.clone()),
            StepRead::Select => StepRead::Select,
            StepRead::Visible(visible) => StepRead::Visible(VisibleAnswer {
                start: self.range(&visible.start)?,
                end: self.range(&visible.end)?,
                from_top: visible.from_top,
                text: visible.text.clone(),
            }),
            StepRead::Move(moved) => StepRead::Move(MoveAnswer {
                from: self.range(&moved.from)?,
                to: self.range(&moved.to)?,
                moved: moved.moved,
                before: moved.before.clone(),
            }),
            StepRead::ComparePoints(order) => StepRead::ComparePoints(*order),
            StepRead::CompareSelection(read) => StepRead::CompareSelection(read.clone()),
            StepRead::Fields(fields) => StepRead::Fields(self.fields(fields)?),
            StepRead::ReadOnly(told) => StepRead::ReadOnly(*told),
            StepRead::Selected(told) => StepRead::Selected(told.clone()),
        })
    }
}

impl<R, E> ProgramAnswer<R, E> {
    /// The answer with each range given by `f` and each element by `g`, or
    /// their first error.
    ///
    /// # Errors
    ///
    /// The first error `f` or `g` gives.
    pub fn through<'a, S, T, X>(
        &'a self,
        f: &mut impl FnMut(&'a R) -> Result<S, X>,
        g: &mut impl FnMut(&'a E) -> Result<T, X>,
    ) -> Result<ProgramAnswer<S, T>, X> {
        let mut through = Through(f, g);
        let mut steps = Vec::with_capacity(self.steps.len());
        for step in &self.steps {
            steps.push(StepAnswer {
                ran: step.ran,
                read: through.read(&step.read)?,
            });
        }
        Ok(ProgramAnswer {
            text: self.text,
            steps,
        })
    }
}

/// A program's answer as a shape: its ranges and elements are objects.
pub enum Answered {}

impl Wire for Answered {
    type Line = ProgramAnswer<ObjectId>;

    fn ids(at: &ProgramAnswer<ObjectId>, out: &mut Vec<ObjectId>) {
        let out = RefCell::new(out);
        let take = |id: &ObjectId| {
            out.borrow_mut().push(*id);
            Ok::<_, Infallible>(())
        };
        let Ok(_) = at.through(&mut &take, &mut &take);
    }

    fn ids_mut(at: &mut ProgramAnswer<ObjectId>, change: &mut dyn FnMut(&mut ObjectId)) {
        let change = RefCell::new(change);
        let changed = |id: &ObjectId| {
            let mut id = *id;
            (change.borrow_mut())(&mut id);
            Ok::<_, Infallible>(id)
        };
        let Ok(changed) = at.through(&mut &changed, &mut &changed);
        *at = changed;
    }

    fn blobs(_: &ProgramAnswer<ObjectId>, _: &mut Vec<Hash>) {}
}

impl<O: UiaObjects> ApiShape<O> for Answered {
    type At = ProgramAnswer<O::Range, O::Element>;
}

impl<A: UiaObjects> Records<A> for Answered {
    /// Each range and element minted its own id: a clone of the live
    /// reference, whose original is let go with the answer.
    fn held(at: ShapeIn<Self, A>, recorder: &'static dyn Writes) -> ShapeIn<Self, Recorded<A>> {
        let Ok(held) = at.through(
            &mut |range: &A::Range| {
                Ok::<_, Infallible>(super::Held::minted(range.clone(), recorder))
            },
            &mut |element: &A::Element| Ok(super::Held::minted(element.clone(), recorder)),
        );
        held
    }

    fn wire(at: &ShapeIn<Self, Recorded<A>>) -> Option<Self::Line> {
        at.through(
            &mut |range: &super::Held<A::Range>| range.id().ok_or(()),
            &mut |element: &super::Held<A::Element>| element.id().ok_or(()),
        )
        .ok()
    }
}

impl<S> Replays<S> for Answered {
    fn resolved(
        at: Self::Line,
        _: &mut dyn FnMut(Hash) -> Option<std::sync::Arc<[u8]>>,
    ) -> Option<Self::Line> {
        Some(at)
    }
}

#[cfg(test)]
#[path = "program_tests.rs"]
mod tests;
