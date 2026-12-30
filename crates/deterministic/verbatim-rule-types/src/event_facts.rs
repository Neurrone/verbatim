//! The facts that only an event has, which it brings beside its control's.

use serde::{Deserialize, Serialize};

use crate::list::OneOrMore;
use crate::names::Property;
use crate::values::{NumberTest, TextTest};

crate::names! {
    /// The name of a fact that only an event has, but for its kind.
    EventFactName {
        Property = "property",
        Activity = "activity",
        ObjectId = "object-id",
        ChildId = "child-id",
    }
}

/// A fact only an event has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventFact {
    /// The property that changed is one of these.
    Property(OneOrMore<Property>),
    /// A notification's activity.
    Activity(OneOrMore<TextTest>),
    /// The activity is empty or only white space.
    BlankActivity,
    /// The MSAA object id, -4 for a window's contents and 0 for the window itself.
    ObjectId(OneOrMore<NumberTest>),
    /// The MSAA child id.
    ChildId(OneOrMore<NumberTest>),
}

impl EventFact {
    /// Which fact it tests.
    #[must_use]
    pub const fn name(&self) -> EventFactName {
        match self {
            Self::Property(_) => EventFactName::Property,
            Self::Activity(_) | Self::BlankActivity => EventFactName::Activity,
            Self::ObjectId(_) => EventFactName::ObjectId,
            Self::ChildId(_) => EventFactName::ChildId,
        }
    }
}
