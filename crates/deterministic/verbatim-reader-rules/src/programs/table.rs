//! The emitter table ([`TABLE`], whose rows are in `execute/steps.rs`): the kinds
//! of step that join a remote program, each with its bound ([`Bound`]). The tests of
//! `crates/verbatim-reader-live/src/program` hold it to what the emitters build. The contract suite holds a case for each kind
//! (`crates/verbatim-api-matrix/src/contract/`), and `cargo xtask ci` fails
//! for a kind with none.
//!
//! # Which steps get a program
//!
//! - **A read of one control is a call.** A program takes about twice as long
//!   for it, so `Read` and its like are not here.
//! - **Steps from control to control are worth a program from two or three,**
//!   or from the first or second where the application answers on a busy
//!   thread, but only where a program can miss nothing: it passes by a child
//!   window of another thread without saying so.
//!
//! `experiments/when-a-program-is-worth-it/readme.md` has the measurements, and
//! `cargo xtask recording batches` lists where recorded batches would gain.
//!
//! # Adding a kind
//!
//! A new step that reads a text edits these files, in this order. Once the first is
//! done, the compiler asks what the readers do with the step, in the fourth; the
//! second is the author's to begin, and then the compiler asks for the third.
//!
//! 1. `crates/deterministic/verbatim-protocol/src/peer/batch.rs`: its row in `steps!`, with its
//!    fields, its answer, the form Core has it in, and its rules, which a number or an
//!    earlier step among its fields asks for. One that answers a
//!    point a later step may start from adds it to `PointOf`. A field of a type that
//!    no step has had says in `declare.rs`, beside it, which rule it asks for.
//! 2. `crates/deterministic/verbatim-windows-calls/src/api/program.rs`: its `Shape`, with
//!    whether it acts on the application in `Shape::acts`, as its row says, its
//!    `StepRead`, and for such a point, its `Of`, which `Of::read_by` says its shape reads.
//! 3. `crates/verbatim-reader-live/src/program/steps.rs`: its instructions and registers.
//! 4. `crates/deterministic/verbatim-reader-rules/src/execute/steps.rs`: its line in the table,
//!    `always_fits` or `goes_on`, its shape, and its reads by calls and by window
//!    messages and its answer. A new point has its arm in `point_of`, and the answer
//!    keeps it among the points found, for which the compiler does not ask.
//!
//! A step that no program runs skips the second and the third, and one that no
//! reader has yet is refused in the fourth. A text read with its controls and
//! formatting is two shapes ([`TextThenFields`]): its answer's own types are in
//! `crates/deterministic/verbatim-protocol/src/peer/fields.rs`, the form a job asks it in is in
//! `step.rs` beside them, and its two answers are made in `execute/formatted.rs`.
//!
//! Then its tests: its costliest shapes (`crates/verbatim-reader-live/src/program/tests.rs`),
//! its case in the contract suite with how two reads of it are compared
//! (`crates/verbatim-api-matrix/src/contract/`), and its row in `matrix.txt`.
//!
//! A kind that a program takes without a bound does not compile. One taken with a
//! bound does:
//!
//! ```
//! # use verbatim_protocol::peer::batch;
//! # use verbatim_reader_rules::programs::table;
//! let _ = table::row::<batch::Caret>();
//! ```
//!
//! Nor does a bound past the limit, 32 units of 400 instructions, compile. One
//! within it does:
//!
//! ```
//! # use verbatim_reader_rules::programs::table::Bound;
//! const FITS: Bound = Bound::always_fits(70, 28, 32);
//! ```
//!
//! Nor does a kind said to go on that does not name what its run leaves. One
//! that names it does:
//!
//! ```
//! # use verbatim_reader_rules::programs::table::{Bound, TextThenFields};
//! const GOES_ON: Bound = Bound::goes_on::<TextThenFields>(70, 28, 32);
//! ```

use verbatim_protocol::peer::batch::OpKind;
use verbatim_windows_calls::api::program::FieldsFrom;

/// The most instructions one program may execute: the platform's limit,
/// with room.
pub const LIMIT: u32 = 10_000;

/// The least that the read of a unit's controls and formatting is lent, with
/// which it reads an ordinary line whole. It stops by itself before what it is
/// lent, and is lent what the program's other steps leave.
pub const FIELDS: u32 = 2_500;

/// What a program that only reads a range's controls and formatting executes at
/// most, but for that read.
pub const ALONE: u32 = 20;

/// The most headers one program reads, which always fit the limit
/// (`a_program_of_the_most_headers_fits`, `crates/verbatim-api-matrix`; Claude,
/// 2026-12-25).
pub const HEADERS_AT_ONCE: usize = 32;

/// How a kind of step stays within a program. There is no third way: a step too
/// large for a program would run by calls unseen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    /// Its largest step fits a program.
    AlwaysFits(Size),
    /// What it always runs, of this size, fits a program beside [`FIELDS`] for
    /// the rest, and its run says where another goes on ([`GoesOn`]).
    GoesOn(Size),
}

/// The most instructions a step executes, checked against [`LIMIT`] when it is
/// made, which the table does as the crate compiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    base: u32,
    per_unit: u32,
}

impl Size {
    const fn new(base: u32, per_unit: u32, units: u16, beside: u32) -> Self {
        let size = Self { base, per_unit };
        #[expect(clippy::as_conversions, reason = "`u32::from` is not const")]
        let units = units as u32;
        assert!(
            size.of(units).saturating_add(beside) <= LIMIT,
            "its largest step does not fit a program"
        );
        size
    }

    const fn of(self, units: u32) -> u32 {
        self.base
            .saturating_add(self.per_unit.saturating_mul(units))
    }
}

impl Bound {
    /// A step of `base` instructions, and `per_unit` more for each of the
    /// `units` it reads one by one at most.
    ///
    /// # Panics
    ///
    /// When that is past [`LIMIT`].
    #[must_use]
    pub const fn always_fits(base: u32, per_unit: u32, units: u16) -> Self {
        Self::AlwaysFits(Size::new(base, per_unit, units, 0))
    }

    /// The same of what `S` always runs, before the part that can go on.
    ///
    /// # Panics
    ///
    /// When that with [`FIELDS`] is past [`LIMIT`].
    #[must_use]
    pub const fn goes_on<S: GoesOn>(base: u32, per_unit: u32, units: u16) -> Self {
        Self::GoesOn(Size::new(base, per_unit, units, FIELDS))
    }
}

/// A kind of step that a program runs. A step of another kind runs by calls.
pub trait Joins {
    /// The kind.
    const KIND: OpKind;
    /// How it stays within a program.
    const BOUND: Bound;
}

/// What of a step a run may leave unread, for another to go on with.
pub trait GoesOn {
    /// Where another run goes on, with the ranges it is given.
    type Rest<R>;
}

/// A text, and then the controls and formatting of its first unit: a step of two
/// shapes. The first is read as a `ReadText`'s answer, and the second, a `Fields`,
/// is of that answer's [`Of::Chunk`](verbatim_windows_calls::api::program::Of::Chunk).
/// The step says so by [`Fused::fields`](crate::execute::Fused::fields) and by its
/// row, which goes on by this. The two are one read,
/// [`FormattedRead`](crate::execute::FormattedRead).
#[derive(Debug)]
pub enum TextThenFields {}

impl GoesOn for TextThenFields {
    type Rest<R> = (FieldsFrom, Vec<R>);
}

/// How far a run of `S` came, in a text of ranges `R`.
#[must_use]
pub enum Reached<S: GoesOn, R> {
    /// All was read.
    Whole,
    /// Another run goes on from here.
    GoesOn(S::Rest<R>),
}

/// One kind of step that joins a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// The step's kind.
    pub kind: OpKind,
    /// How it stays within a program.
    pub bound: Bound,
}

/// The row of `S`.
#[must_use]
pub const fn row<S: Joins>() -> Row {
    Row {
        kind: S::KIND,
        bound: S::BOUND,
    }
}

/// Declares each kind once, `cargo xtask ci` reading the lines by
/// `<kind> => Bound::`.
macro_rules! table {
    ($($kind:ident => $bound:expr,)+) => {
        $(impl $crate::programs::table::Joins for verbatim_protocol::peer::batch::$kind {
            const KIND: verbatim_protocol::peer::batch::OpKind =
                verbatim_protocol::peer::batch::OpKind::$kind;
            const BOUND: $crate::programs::table::Bound = $bound;
        })+

        /// The rows, one per kind a program runs.
        pub const TABLE: &[$crate::programs::table::Row] =
            &[$($crate::programs::table::row::<verbatim_protocol::peer::batch::$kind>()),+];
    };
}
pub(crate) use table;

pub use crate::execute::TABLE;

impl Row {
    /// The most instructions a step of its kind executes reading `units`
    /// units one by one, but for a part that can go on.
    #[must_use]
    pub const fn worst(self, units: u32) -> u32 {
        match self.bound {
            Bound::AlwaysFits(size) | Bound::GoesOn(size) => size.of(units),
        }
    }

    /// Whether it has a part that can go on, which is lent what is left.
    pub(super) const fn goes_on(self) -> bool {
        matches!(self.bound, Bound::GoesOn(_))
    }
}
