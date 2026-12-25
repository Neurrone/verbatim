//! What the parts of the program that reads controls and formatting
//! ([`super::fields`]) execute at most, which it is charged: the matrix holds the
//! sum charged to what a run is counted to execute.

/// A control around the range, found and started.
pub(super) const ABOVE: i32 = 63;
/// The parts outside the loops, but for a property each in the request.
pub(super) const ONCE: i32 = 125;
/// A child met.
pub(super) const CHILD: i32 = 25;
/// One that is in none of those open.
pub(super) const NEW: i32 = 10;
/// One in the range, cut to it, with the text before it.
pub(super) const PLACED: i32 = 35;
/// A child gone into, left again, and read again at the end.
pub(super) const ENTER: i32 = 52;
/// The read of its one child's id.
pub(super) const ALONE: i32 = 13;
/// A child with children of its own, whose end comes later.
pub(super) const FRAME: i32 = 36;
/// The last child of a range found, by which the others are placed.
pub(super) const LAST: i32 = 14;
/// The end of a range's children.
pub(super) const REST: i32 = 26;
/// A run of text, but for its attributes.
pub(super) const TEXT: i32 = 32;
/// One attribute of it.
pub(super) const ATTRIBUTE: i32 = 9;
/// What the annotation types tell of a stretch read whole.
pub(super) const ANNOTATED: i32 = 8;
/// A range taken up again from the run before.
pub(super) const RESUMED: i32 = 28;
/// A control open in it, but for each number of its runtime id.
pub(super) const OPEN: i32 = 6;
/// A step of a split to the next unit, with the end of the split.
pub(super) const PIECE: i32 = 40;
