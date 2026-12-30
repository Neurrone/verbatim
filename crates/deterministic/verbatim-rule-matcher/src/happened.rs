//! An event as rules are judged of it: what each kind says of itself.

use verbatim_rule_types::{
    Event, EventFact, FocusEvent, FocusKind, MsaaKind, Property, UiaKind, UiaPlainKind,
};

use super::values::{Passes as _, is_blank};

/// A kind of event that gives a control the focus and that MSAA alone tells of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MsaaStart {
    /// A window comes to the front.
    Foreground,
    /// A menu opens.
    MenuStart,
}

impl MsaaStart {
    /// The same among every kind that gives a focus.
    const fn kind(self) -> FocusKind {
        match self {
            Self::Foreground => FocusKind::Foreground,
            Self::MenuStart => FocusKind::MenuStart,
        }
    }
}

/// An event, with the facts that only it has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Happened {
    /// One of MSAA's.
    Msaa {
        /// Which.
        kind: MsaaKind,
        /// The object it names, -4 for a window's contents and 0 for the window itself.
        object_id: i32,
        /// The child it names, 0 for the object itself.
        child_id: i32,
    },
    /// The same of an object that Core found itself and that no ids name: it passes
    /// no test of them, and fills no window.
    MsaaUnnamed(MsaaKind),
    /// One of MSAA's whose focus a rule gave to an element of UI Automation: it passes
    /// no test of ids, and whether the element fills a window is asked of that one. An
    /// element that got an MSAA focus is judged as any element with a focus.
    MsaaToElement(MsaaStart),
    /// One of UI Automation's that carries nothing more.
    Uia(UiaPlainKind),
    /// UI Automation's change of this property, which says its kind.
    UiaChange(Property),
    /// The same of an element's states, where Core found the change itself and so not
    /// which property it is of: it passes no test of one.
    UiaStatesChange,
    /// UI Automation's notification.
    UiaNotification {
        /// What it is about, in its program's words.
        activity: String,
    },
}

impl Happened {
    /// The event.
    #[must_use]
    pub const fn event(&self) -> Event {
        match self {
            Self::Msaa { kind, .. } | Self::MsaaUnnamed(kind) => Event::Msaa(*kind),
            Self::MsaaToElement(kind) => FocusEvent::Msaa(kind.kind()).event(),
            Self::Uia(kind) => Event::Uia(kind.kind()),
            Self::UiaChange(property) => Event::Uia(property.change()),
            Self::UiaStatesChange => Event::Uia(UiaKind::StateChange),
            Self::UiaNotification { .. } => Event::Uia(UiaKind::Notification),
        }
    }

    /// The object and the child it names, if it is one of MSAA's.
    pub(super) const fn ids(&self) -> Option<(i32, i32)> {
        match self {
            Self::Msaa {
                object_id,
                child_id,
                ..
            } => Some((*object_id, *child_id)),
            Self::MsaaUnnamed(_)
            | Self::MsaaToElement(_)
            | Self::Uia(_)
            | Self::UiaChange(_)
            | Self::UiaStatesChange
            | Self::UiaNotification { .. } => None,
        }
    }

    /// Whether it says this of itself. A rule names no fact that one of its events
    /// does not have.
    pub(super) fn tells(&self, fact: &EventFact) -> bool {
        match (fact, self) {
            (EventFact::Property(names), Self::UiaChange(property)) => {
                names.iter().any(|name| name == property)
            }
            (EventFact::Activity(tests), Self::UiaNotification { activity }) => {
                tests.passes(activity)
            }
            (EventFact::BlankActivity, Self::UiaNotification { activity }) => is_blank(activity),
            (EventFact::ObjectId(tests), Self::Msaa { object_id, .. }) => {
                tests.passes(&i64::from(*object_id))
            }
            (EventFact::ChildId(tests), Self::Msaa { child_id, .. }) => {
                tests.passes(&i64::from(*child_id))
            }
            (
                EventFact::Property(_),
                Self::Msaa { .. }
                | Self::MsaaUnnamed(_)
                | Self::MsaaToElement(_)
                | Self::Uia(_)
                | Self::UiaStatesChange
                | Self::UiaNotification { .. },
            )
            | (
                EventFact::Activity(_) | EventFact::BlankActivity,
                Self::Msaa { .. }
                | Self::MsaaUnnamed(_)
                | Self::MsaaToElement(_)
                | Self::Uia(_)
                | Self::UiaChange(_)
                | Self::UiaStatesChange,
            )
            | (
                EventFact::ObjectId(_) | EventFact::ChildId(_),
                Self::MsaaUnnamed(_)
                | Self::MsaaToElement(_)
                | Self::Uia(_)
                | Self::UiaChange(_)
                | Self::UiaStatesChange
                | Self::UiaNotification { .. },
            ) => false,
        }
    }
}
