//! UIA remote operations (decision D1): programs that run inside
//! a UIA provider's process, so work that would take many cross-process
//! round trips takes one.
//!
//! Calls Windows' own API, the `WinRT` class
//! `Windows.UI.UIAutomation.Core.CoreAutomationRemoteOperation`, as NVDA
//! does. Two layers, which the rewrite's Windows `Platform`
//! (`verbatim-live`) builds its programs on:
//!
//! - The instruction set ([`Opcode`], [`Instruction`]) and the typed
//!   program [`Builder`], in which each register's Rust type says what it
//!   holds ([`Reg`] and the [`kind`] markers) and control flow computes its
//!   own jump offsets. Every instruction records the Rust line that emitted
//!   it, so a failing instruction's index maps back to its source.
//! - Execution: an [`Operation`] imports elements and text ranges, runs,
//!   and maps a failure to an [`Error`] carrying the failing instruction's
//!   index and source location; an [`Outcome`] converts requested registers
//!   to Rust values, elements arriving with the cache the program filled;
//!   [`counting`] counts the instructions programs execute, to measure them
//!   against the platform's limit on one run.
//!
//! The crate is Windows-specific and GPL like NVDA, from which the
//! instruction table and builder design are ported.
//!
//! Tier: Windows-specific. It runs on whichever outpost worker executes a program, and a program is a blocking call, so it runs only on a deadline-guarded worker. The crate ports NVDA's framework (`nvda/source/UIAHandler/_remoteOps/`), with attribution in each file. Start reading at `Builder`, then `Operation`.
//!
//! - A program's register types are Rust types, and control flow computes its own jump offsets, so no program names a register of the wrong kind or a jump that lands off an instruction.
//! - A failing instruction's index maps back to the Rust line that emitted it.
//! - A program stays under the platform's limit on instructions executed in one run, which `counting` measures.

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]

mod builder;
mod error;
mod instruction;
mod opcode;
mod operation;

pub use builder::{Builder, Index, Numeric, Ordered, Reg, kind};
pub use error::{Error, Failure};
pub use instruction::{Instruction, OperandId, TypeTest};
pub use opcode::{
    Comparison, NavigationDirection, Opcode, PointProperty, RectProperty, Status, pattern_method,
    pattern_related_object_method,
};
pub use operation::{
    Import, Operation, Outcome, ProgramCache, Read, Received, StrRead, Value, counting, work,
};
