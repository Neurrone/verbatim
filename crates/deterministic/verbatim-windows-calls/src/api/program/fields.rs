//! The read of a range's controls and formatting, `Fields`: what it asks, what its
//! registers hold, and where it stopped, for another to go on with.

use serde::{Deserialize, Serialize};

use super::super::uia::{UiaAttributeId, UiaPropertyId};
use super::{Got, RangeGot, ReadOnly, Spot, Text};
use crate::raw::Raw;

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
    pub(super) fn spots(&self) -> Vec<Spot> {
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
    /// The attributes read of each run of text.
    pub attributes: Vec<UiaAttributeId>,
    /// The most instructions it executes: it stops before.
    pub lent: u32,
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
    /// The name of the first item selected in each that is a combo box with no
    /// `Value` pattern, no text where none is selected. None for any other, where
    /// the program had no room left, and where a read failed; empty where nothing
    /// was asked of any.
    pub selected: Got<Vec<Option<Raw>>>,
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
