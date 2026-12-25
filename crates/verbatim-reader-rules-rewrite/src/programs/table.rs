//! The emitter table: the text steps a remote program runs, each with its
//! declared worst case in instructions executed, which `tests.rs` holds to
//! what the emitters build. The contract suite holds a case for each row
//! (`crates/verbatim-api-matrix/src/contract/`), and `cargo xtask ci` fails
//! for a row with none.

use verbatim_protocol::peer::batch::OpKind;

/// The most instructions one program may execute: the platform's limit,
/// with room.
pub const LIMIT: u32 = 10_000;

/// One fusable step kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// The step's kind.
    pub kind: OpKind,
    /// The instructions its step adds to a program at most, before any
    /// per-unit cost.
    pub base: u32,
    /// The instructions each unit it reads adds, for a step that reads
    /// several.
    pub per_unit: u32,
}

/// The rows, one per kind a program runs. A step of another kind runs by
/// calls.
// PERF(port): the walk kinds run by calls until they gain rows, as the old builder's walks did.
pub const TABLE: [Row; 9] = [
    Row {
        kind: OpKind::Caret,
        base: 54,
        per_unit: 0,
    },
    Row {
        kind: OpKind::ReadText,
        base: 70,
        per_unit: 28,
    },
    // Its text, as `ReadText`'s; its controls are lent the rest ([`FIELDS`]).
    Row {
        kind: OpKind::ReadTextWithFormatting,
        base: 70,
        per_unit: 28,
    },
    Row {
        kind: OpKind::ReadRange,
        base: 45,
        per_unit: 0,
    },
    Row {
        kind: OpKind::Select,
        base: 44,
        per_unit: 0,
    },
    Row {
        kind: OpKind::Visible,
        base: 35,
        per_unit: 0,
    },
    Row {
        kind: OpKind::Move,
        base: 37,
        per_unit: 0,
    },
    Row {
        kind: OpKind::ComparePoints,
        base: 16,
        per_unit: 0,
    },
    Row {
        kind: OpKind::CompareSelection,
        base: 76,
        per_unit: 0,
    },
];

/// The least that the read of a unit's controls and formatting is lent, with
/// which it reads an ordinary line whole. It stops by itself before what it is
/// lent, and is lent what the program's other steps leave.
pub const FIELDS: u32 = 2_500;

/// What a program that only reads a range's controls and formatting executes at
/// most, but for that read.
pub const ALONE: u32 = 20;

/// The row of `kind`, if a program runs it.
#[must_use]
pub fn row(kind: OpKind) -> Option<Row> {
    TABLE.iter().copied().find(|row| row.kind == kind)
}

impl Row {
    /// The most instructions a step of its kind executes reading `units`
    /// units one by one.
    #[must_use]
    pub const fn worst(self, units: u32) -> u32 {
        self.base
            .saturating_add(self.per_unit.saturating_mul(units))
    }
}
