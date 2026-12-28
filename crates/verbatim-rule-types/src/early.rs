//! A refusal that the listener judges as it hears an event, before any call
//! to the application.

use serde::{Deserialize, Serialize};
use verbatim_model::required::present;

use crate::event::Event;
use crate::list::OneOrMore;
use crate::names::{HeardText, MsaaKind, UiaKind};
use crate::rule::{ClassFact, Matcher};
use crate::values::{NumberTest, TextTest};

/// A built-in rule whose action is `refuse` and which tests only what the
/// listener has as it hears the event. Every other one is judged by Core. The
/// variant says which facts it tests, since each interface's events bring
/// their own beside the window's classes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EarlyRefusal {
    /// By the window's classes alone, or by nothing but the kind.
    ByWindow {
        /// The events it refuses.
        events: OneOrMore<Event>,
        /// What must hold of them, or `None` for a rule on every one.
        #[serde(deserialize_with = "present")]
        when: Option<Matcher<ClassFact>>,
    },
    /// By what MSAA's events bring too.
    ByMsaa {
        /// The events it refuses.
        kinds: OneOrMore<MsaaKind>,
        /// What must hold of them.
        when: Matcher<MsaaHeardFact>,
    },
    /// By what UI Automation's events bring too.
    ByUia {
        /// The events it refuses, never a foreground, of which Windows tells
        /// with no element.
        kinds: OneOrMore<UiaKind>,
        /// What must hold of them.
        when: Matcher<UiaHeardFact>,
    },
}

/// A fact the listener has as it hears an MSAA event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MsaaHeardFact {
    /// One of the window's classes.
    Class(ClassFact),
    /// The object id, -4 for an event about the window itself.
    ObjectId(OneOrMore<NumberTest>),
    /// The child id.
    ChildId(OneOrMore<NumberTest>),
    /// The control fills its window, by the ids.
    IsWindowContent,
}

/// A fact the listener has as it hears a UI Automation event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiaHeardFact {
    /// One of the window's classes.
    Class(ClassFact),
    /// One of the element's texts.
    Text(HeardText, OneOrMore<TextTest>),
    /// The text is missing, empty, or only Unicode white space.
    Blank(HeardText),
}
