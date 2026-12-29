//! The messages the end-to-end harness finds lines by, and the file it
//! finds the most in, named once so that the process that writes one and
//! the check that reads it cannot part.

use crate::{Category, LineKind};

/// The file in a launch's log folder that the guardian, every Core and the
/// recording process write to.
pub const VERBATIM_LOG: &str = "verbatim.log";

/// The closing line's, the last line of a process that ended deliberately,
/// with the count of its lines lost as `dropped`.
pub const LOG_ENDS: &str = "the log ends";

/// A child's deliberate end's, whose log must have a closing line, with the
/// ended process's name as `process`.
pub const ENDED: &str = "a process ended deliberately";

/// An outpost's that now holds its program, with the program's file name
/// as `exe`, its `pid` and the time it was `created`.
pub const ASSIGNED: &str = "the outpost has its program";

/// The category and the kind of the lines the harness's checks read a fact
/// from, [`ENDED`] and [`ASSIGNED`], which [`crate::read_by_harness!`]
/// writes: a launch of the harness's writes them at every level.
/// [`LOG_ENDS`] passes no filter.
pub const READ: (Category, LineKind) = (Category::Processes, LineKind::Info);
