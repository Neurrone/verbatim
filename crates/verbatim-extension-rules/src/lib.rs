//! The rules by which extensions correct what applications report wrongly:
//! the parser of the `module.toml` they are written in, and when each rule is
//! judged. The format is a public contract, defined with its
//! reasons in `docs/design/extension-rules.md`; the types of a parsed rule are
//! `verbatim-rule-types`', which this crate does not export again.
//!
//! [`load`] takes a file's text and gives either a [`Module`] or every
//! [`Refusal`]: one mistake refuses the whole file. What a [`Module`] holds
//! has passed every check, so whatever matches its rules checks nothing
//! again, `verbatim-rule-matcher` among them, which judges one. Core holds it as
//! [`Module::held`] gives it.
//!
//! Tier: logic, since Core reads the modules' files and its replay reads them
//! again from the recorded text. It has no thread, no I/O and nothing
//! Windows-specific. Start reading at [`load`], and for a rule's cost at
//! [`Judged`].
//!
//! - Another control is a path of dotted words everywhere: a match nests its
//!   steps, and an action has a `ControlPath`, which `path.rs` reads and
//!   finds in the match.
//! - What the format has and this Verbatim does not yet is the caller's to
//!   say ([`Supported`]), for each moment at which a rule is judged, and
//!   nothing is supported unless it is said: Core holds the one table.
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
mod built_in;
mod denial;
mod early;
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
mod support;
mod uses;
mod values;

pub use action::{Action, ControlKey, EventWord, OnEvent, WindowKey};
pub use built_in::{built_in_window_rules, seen_by_built_in_rules};
pub use early::early_refusal;
pub use file::{Module, load};
pub use moment::{Judged, Moment};
pub use names::{Fact, RuleKind};
pub use reads::{Asked, Place, Read, Start};
pub use refusal::{Refusal, RuleName, Warning};
pub use support::{Judges, Supported};
