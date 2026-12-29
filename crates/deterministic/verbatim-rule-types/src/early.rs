//! A refusal that the listener judges before it tells Core of an event.

use serde::{Deserialize, Serialize};
use verbatim_model::required::present;

use crate::event::Event;
use crate::list::OneOrMore;
use crate::names::{MsaaKind, UiaKind};
use crate::rule::{ClassFact, Matcher};
use crate::texts::EarlyText;
use crate::values::{NumberTest, TextTest};

/// A built-in rule whose action is `refuse` and which tests only what the
/// listener has before it tells Core of the event: without a call to the
/// application, but for the class of a UI Automation element's window, which
/// its check may walk up to find. Every other one is judged by Core. The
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
        when: Matcher<MsaaEarlyFact>,
    },
    /// By what UI Automation's events bring too.
    ByUia {
        /// The events it refuses.
        kinds: OneOrMore<UiaElementKind>,
        /// What must hold of them.
        when: Matcher<UiaEarlyFact>,
    },
}

/// A kind of UI Automation event that tells of an element: any but the
/// foreground, which Windows tells of a window; on the wire the kind, of which
/// the foreground does not decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "UiaKind", into = "UiaKind")]
pub struct UiaElementKind(UiaKind);

impl UiaElementKind {
    /// The same kind, or `None` for the foreground.
    #[must_use]
    pub fn new(kind: UiaKind) -> Option<Self> {
        (kind != UiaKind::Foreground).then_some(Self(kind))
    }

    /// The same among every kind.
    #[must_use]
    pub const fn get(self) -> UiaKind {
        self.0
    }
}

impl TryFrom<UiaKind> for UiaElementKind {
    type Error = &'static str;

    fn try_from(kind: UiaKind) -> Result<Self, Self::Error> {
        Self::new(kind).ok_or("a foreground is told of a window, not of an element")
    }
}

impl From<UiaElementKind> for UiaKind {
    fn from(kind: UiaElementKind) -> Self {
        kind.get()
    }
}

/// A fact the listener has of an MSAA event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MsaaEarlyFact {
    /// One of the window's classes.
    Class(ClassFact),
    /// The object id, -4 for a window's contents and 0 for the window itself.
    ObjectId(OneOrMore<NumberTest>),
    /// The child id.
    ChildId(OneOrMore<NumberTest>),
    /// The control fills its window, by the ids.
    IsWindowContent,
}

/// A fact the listener has of a UI Automation event that tells of an element.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiaEarlyFact {
    /// One of the window's classes, once the check has found the window.
    Class(ClassFact),
    /// One of the element's texts.
    Text(EarlyText, OneOrMore<TextTest>),
    /// The text is missing, empty, or only Unicode white space.
    Blank(EarlyText),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_by_an_element_is_never_of_a_foreground() {
        let decoded = |kind| {
            let when = r#"{"Fact":{"Blank":"AutomationId"}}"#;
            serde_json::from_str::<EarlyRefusal>(&format!(
                r#"{{"ByUia":{{"kinds":["{kind}"],"when":{when}}}}}"#
            ))
        };
        decoded("Notification").unwrap();
        assert!(decoded("Foreground").is_err());
    }
}
