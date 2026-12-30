//! The types of a parsed rule of an extension, which Core holds and sends to
//! the readers. What each means to an author is in
//! `docs/design/extension-rules.md`.
//!
//! `verbatim-extension-rules` makes them from a `module.toml` and says when
//! each rule is judged, and `verbatim-rule-matcher` judges them. They are apart
//! from both because the protocol may reach only vocabulary.
//!
//! Tier: vocabulary. It has no thread, no I/O and nothing Windows-specific.
//! Start reading at [`Rule`], and for what a reader is sent at
//! [`ListenerRules`] and [`WindowRules`].
//!
//! - A rule is about a window, an event or a control, and each kind is a type
//!   of its own. So a window rule has no place for a control's fact, only an
//!   event rule has one for an event's, and another control is at most
//!   [`MOST_STEPS`] steps away by the types.
//! - A type that cannot hold every value of its fields has one checked
//!   constructor, and decodes through it. What no type says, such as that a
//!   rule's facts suit its backend, a field's or variant's docs do, and only
//!   the parser makes such a rule.
//! - Every closed list of names is one [`names!`] declaration. Roles and
//!   states are the model's; those the design lists and the model lacks are
//!   in `planned.rs`, whose tests fail once the model gains one.
//! - A text of a control that a rule can name is one row of [`Text`]'s list, which
//!   also says who has it and when.
//! - A fact of a control, or of a focus, that is true or false is one row of
//!   [`ControlFlag`]'s list, or [`FocusFlag`]'s. The row says what a test of it says
//!   of the control, and a control's also when it is known; every flag of a focus is
//!   known at one moment.
//! - What a rule can name of a window beside its classes is one row of
//!   [`window_facts!`], which the parser and the matcher are made from.
//! - What the listener judges is an [`EarlyRefusal`], which can hold only facts
//!   the listener has before it tells Core: without a call to the application,
//!   but for the class of a UI Automation element's window, which its check may
//!   walk up to find.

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

mod applications;
mod early;
mod event;
mod event_facts;
mod flags;
mod further;
mod ids;
mod known;
mod list;
mod module;
mod names;
mod planned;
mod rule;
mod sent;
mod texts;
mod values;
mod vocabulary;

pub use applications::{Applications, EmptyName, ProgramName};
pub use early::{EarlyRefusal, MsaaEarlyFact, UiaEarlyFact, UiaElementKind};
pub use event::{Event, FocusEvent};
pub use event_facts::{EventFact, EventFactName};
pub use flags::{ControlFlag, FocusFlag};
pub use further::{FurtherFact, FurtherName, OrMissing, ToldBy};
pub use ids::{ModuleName, RuleId};
pub use known::{MsaaKnown, Says, UiaGives, UiaKnown};
pub use list::OneOrMore;
pub use module::{Module, Origin};
pub use names::{
    Behaviour, ControlType, FocusKind, MsaaKind, OneStep, Pattern, Presentation, Property,
    Relative, Transform, UiaKind, UiaPlainKind,
};
pub use planned::{ModelName, OfModel, PlannedName, RoleName, StateName};
pub use rule::{
    AttributeFact, AttributeTest, Backends, Change, Changed, Changes, ChildCount, ClassFact,
    ClassPart, ClassStep, ControlPath, ControlRule, EventAction, EventRule, EventRuleFact,
    FirstStepFact, FocusAction, FocusTest, LevelChange, MOST_CONTROLS_SEEN, MOST_STEPS, Matcher,
    NearFact, NoSuchChange, ObjectFact, RenameFact, Rule, RuleFact, SetTest, Step, TextChange,
    TextSource, WindowClass, WindowFact, WindowRule,
};
pub use sent::{ForPrograms, ListenerRules, Named, RulesGeneration, RulesInUse, WindowRules};
pub use texts::{EarlyText, SpokenText, Text};
pub use values::{NumberTest, TextTest, VersionTest, Word};
pub use vocabulary::Vocabulary;
