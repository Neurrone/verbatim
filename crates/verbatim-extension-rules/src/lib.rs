//! The rules by which extensions correct what applications report wrongly:
//! the parser of the `module.toml` they are written in, when each rule is judged,
//! and the judging itself. The format is a public contract, defined with its
//! reasons in `docs/design/extension-rules.md`; the types of a parsed rule are
//! `verbatim-rule-types`', which this crate does not export again.
//!
//! [`load`] takes a file's text and gives either a [`Module`] or every
//! [`Refusal`]: one mistake refuses the whole file. What a [`Module`] holds
//! has passed every check, so whatever matches its rules checks nothing
//! again. [`Judge`] judges one against a window, event or control, by the answers
//! in a [`Table`], and gives the questions that are still open; it calls nothing.
//!
//! Tier: logic, since Core and the readers both apply rules. It has no
//! thread, no I/O and nothing Windows-specific. Start reading at [`load`],
//! for a rule's cost at [`Judged`], and for its judging at [`Judge`].
//!
//! - Another control is a path of dotted words everywhere: a match nests its
//!   steps, and an action has a `ControlPath`, which `path.rs` reads and
//!   finds in the match.
//! - What the format has and this Verbatim does not yet is the caller's to
//!   say ([`Supported`]): Core owns both lists.
//! - A mistake is a `Refused`, which only recording a refusal makes, so
//!   the parser cannot drop part of a file without saying why.
//! - When a rule is judged, and what it reads, is worked out from the rule
//!   ([`Judged`]) and never stored beside it. Whether the listener judges it
//!   is whether it can be an `EarlyRefusal` ([`early_refusal`]).

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

mod absence;
mod action;
mod advice;
mod denial;
mod early;
mod evaluate;
mod file;
mod kinds;
mod level;
mod matcher;
mod moment;
mod names;
mod not_toml;
mod path;
mod raw;
mod reads;
mod refusal;
mod rule_parser;
mod sections;
mod uses;
mod values;

pub use early::early_refusal;
pub use evaluate::{
    Answer, Ask, Class, ControlNumber, Copied, End, Happened, Judge, Many, NamedBy, NamedChild,
    Outcome, Question, Questions, Table, Told, Way,
};
pub use file::{Module, Origin, Supported, load};
pub use moment::{Judged, Moment};
pub use names::{Fact, RuleKind};
pub use reads::{Asked, Place, Read, Start};
pub use refusal::{Refusal, RuleName, Warning};
