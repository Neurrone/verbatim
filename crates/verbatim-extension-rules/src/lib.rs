//! The rules by which extensions correct what applications report wrongly:
//! their types, and the parser of the `module.toml` they are written in.
//! The format is a public contract, defined with its reasons in
//! `docs/design/extension-rules.md`.
//!
//! [`load`] takes a file's text and gives either a [`Module`] or every
//! [`Refusal`]: one mistake refuses the whole file. What a [`Module`] holds
//! has passed every check, so whatever matches its rules checks nothing
//! again. Nothing here judges a rule against a window, event or control.
//!
//! Tier: logic, since Core and the readers both apply rules. It has no
//! thread, no I/O and nothing Windows-specific. Start reading at [`Rule`].
//!
//! - A rule's kind fixes what its matcher can hold ([`About`]): a rule on a
//!   window has no place for a control's fact, only a rule on an event has
//!   one for an event's, and another control is at most three steps
//!   away by their types.
//! - Another control is a path of dotted words everywhere: a match nests its
//!   steps, and an action has a [`ControlPath`], which `path.rs` reads and
//!   finds in the match.
//! - What the format has and this Verbatim does not yet is the caller's to
//!   say ([`Supported`]): Core owns both lists.
//! - A mistake is a `Refused`, which only recording a refusal makes, so
//!   the parser cannot drop part of a file without saying why.
//! - Every closed list of names is one `names!` declaration in `names.rs`.
//!   Roles and states are the model's; those the design lists and the model
//!   lacks are in `planned.rs`, whose tests fail once the model gains one.
//! - When a rule is judged, and what it reads, is worked out from the rule
//!   ([`Rule::moments`], [`Rule::reads`]) and never stored beside it.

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
mod denial;
mod event;
mod file;
mod matcher;
mod moment;
mod names;
mod path;
mod planned;
mod raw;
mod refusal;
mod rule;
mod sections;
mod values;

pub use event::{Event, FocusEvent};
pub use file::{Applications, Module, Origin, ProgramName, Supported, load};
pub use moment::{Moment, Read};
pub use names::{
    Behaviour, ControlType, Fact, FocusKind, MsaaKind, OneStep, Pattern, Presentation, Property,
    Relative, SpokenText, Text, Transform, UiaKind,
};
pub use planned::{ModelName, PlannedName, RoleName, StateName};
pub use refusal::{Refusal, RuleName, Warning};
pub use rule::{
    About, AttributeFact, AttributeTest, Backends, Change, Changes, ChildCount, ClassPart,
    ClassStep, ControlPath, EventAction, EventFact, EventRule, EventRuleFact, FirstStepFact,
    FocusAction, FocusTest, LevelChange, MOST_CONTROLS_SEEN, Matcher, NearFact, ObjectFact,
    OneOrMore, RenameFact, Rule, RuleFact, SetTest, Step, TextChange, TextSource, WindowClass,
    WindowFact, WindowRule,
};
pub use values::{NumberTest, OrderedTest, TextTest, Version, VersionTest, Word};
