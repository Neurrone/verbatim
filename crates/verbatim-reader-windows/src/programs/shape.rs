//! What a program is built from: each fusable step's shape, everything
//! its emitter needs but the objects the program imports, which is the
//! program cache's key.

use verbatim_model::peer::batch::PointOf;
use verbatim_reader_rules_rewrite::platform::RangeUnit;

/// Where a step's point is, for its program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

/// Which point of an earlier step's read ([`PointOf`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Of {
    /// A `Caret`'s caret.
    Caret,
    /// A `Caret`'s selection start.
    SelectionStart,
    /// A `Caret`'s selection end.
    SelectionEnd,
    /// The start of a `ReadText`'s first unit.
    ChunkStart,
    /// The end of a `ReadText`'s first unit.
    ChunkEnd,
    /// The start of what a `Visible` read.
    VisibleStart,
    /// Its end.
    VisibleEnd,
    /// Where a `Move` landed.
    Moved,
}

impl From<PointOf> for Of {
    fn from(of: PointOf) -> Self {
        match of {
            PointOf::Caret => Self::Caret,
            PointOf::SelectionStart => Self::SelectionStart,
            PointOf::SelectionEnd => Self::SelectionEnd,
            PointOf::ChunkStart => Self::ChunkStart,
            PointOf::ChunkEnd => Self::ChunkEnd,
            PointOf::VisibleStart => Self::VisibleStart,
            PointOf::VisibleEnd => Self::VisibleEnd,
            PointOf::Moved => Self::Moved,
        }
    }
}

impl Of {
    /// Whether a step of `shape` reads it.
    pub const fn read_by(self, shape: &Shape) -> bool {
        matches!(
            (self, shape),
            (
                Self::Caret | Self::SelectionStart | Self::SelectionEnd,
                Shape::Caret { .. }
            ) | (Self::ChunkStart | Self::ChunkEnd, Shape::ReadText { .. })
                | (Self::VisibleStart | Self::VisibleEnd, Shape::Visible)
                | (Self::Moved, Shape::Move { .. })
        )
    }
}

/// A movement by units, positive forward.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Movement {
    /// The unit: one of UI Automation's, or the document.
    pub unit: RangeUnit,
    /// How many, and which way.
    pub count: i32,
}

/// The two ends of a range, and the points past the characters at them
/// when it runs through the character at its later end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reading {
    /// As one span, its end moved by this unit.
    Span(RangeUnit),
    /// One by one, by this unit of UI Automation's.
    Units(RangeUnit),
}

/// One step as its program reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
}

/// A program's steps, each by its shape, in order: the program cache's key.
/// Every point a step takes of an earlier step's read names a step before
/// it that reads that point, as [`Shapes::push`] checks; the ranges it
/// imports are numbered outside it, as they are found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Shapes(Vec<Shape>);

impl Shapes {
    /// None yet.
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Takes `shape` as the next step, or gives it back when one of its
    /// points names no step before it, or a point that step does not read.
    ///
    /// # Errors
    ///
    /// `shape`, not taken.
    pub fn push(&mut self, shape: Shape) -> Result<(), Shape> {
        let read = |spot| match spot {
            Spot::Step(step, of) => self.0.get(step).is_some_and(|before| of.read_by(before)),
            Spot::Start | Spot::End | Spot::Imported(_) => true,
        };
        if shape.spots().into_iter().all(read) {
            self.0.push(shape);
            Ok(())
        } else {
            Err(shape)
        }
    }

    /// Its steps' shapes, in order.
    pub fn iter(&self) -> std::slice::Iter<'_, Shape> {
        self.0.iter()
    }

    /// Whether it has no step.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Shape {
    /// Its points.
    pub fn spots(&self) -> Vec<Spot> {
        match self {
            Self::Caret { .. } | Self::Visible => Vec::new(),
            Self::ReadText { at, .. } | Self::Move { at, .. } => vec![*at],
            Self::ReadRange(ends) | Self::Select(ends) => ends.spots().collect(),
            Self::ComparePoints { point, than } => vec![*point, *than],
        }
    }

    /// How many units it reads one by one, for its worst case.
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
            | Self::ComparePoints { .. } => 0,
        }
    }
}
