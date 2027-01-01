//! What is registered: each subscription, with the properties its elements
//! arrive with, and the scope.

use std::sync::Arc;

use windows::Win32::UI::Accessibility::{IUIAutomationElement, UIA_EVENT_ID, UIA_PROPERTY_ID};
use windows::core::AgileReference;

use super::{
    ActiveTextPositionCallback, ElementCallback, EventCallback, NotificationCallback,
    PropertyCallback, PropertyValueCallback, StructureCallback,
};
use crate::focus::FocusCallback;

/// The properties an outpost follows on the focus, by UI Automation's id:
/// the event table's one list (`verbatim_protocol::peer::tell::event_source::FOLLOWED`),
/// in its order.
#[must_use]
pub fn followed_properties() -> Vec<UIA_PROPERTY_ID> {
    verbatim_protocol::peer::tell::event_source::FOLLOWED
        .iter()
        .map(|(property, _)| UIA_PROPERTY_ID(property.0))
        .collect()
}

/// Where a registration listens.
#[derive(Clone)]
pub enum Scope {
    /// Nowhere, until retargeted.
    Nothing,
    /// The subtree of each of these elements, such as windows' elements.
    /// The caller looks a window's element up itself, on a thread that
    /// serves the window's application, so the registering thread makes
    /// no connection by handle.
    Subtrees(Vec<AgileReference<IUIAutomationElement>>),
    /// The whole desktop: the subtree of the root element.
    Desktop,
    /// Exactly these elements, not their descendants.
    Elements(Vec<AgileReference<IUIAutomationElement>>),
}

/// What a registration listens for. Its callbacks receive each event's
/// element, whose cache [`crate::ById::delivered`] reads by the part's ids.
#[derive(Clone)]
pub enum Subscription {
    /// Changes to these properties.
    Properties {
        /// The properties to watch.
        properties: Vec<UIA_PROPERTY_ID>,
        /// Called for each change.
        callback: PropertyCallback,
    },
    /// Changes to these properties, with the new value of each, for a
    /// caller that records it (`verbatim-event-record`).
    PropertyValues {
        /// The properties to watch.
        properties: Vec<UIA_PROPERTY_ID>,
        /// Called for each change.
        callback: PropertyValueCallback,
    },
    /// Changes to the structure of the tree under the scope, for a caller
    /// that records it (`verbatim-event-record`).
    Structure {
        /// Called for each change.
        callback: StructureCallback,
    },
    /// An automation event, such as `SelectionItem_ElementSelected` or
    /// `MenuOpened`.
    Event {
        /// The event to watch.
        event: UIA_EVENT_ID,
        /// Called for each event.
        callback: ElementCallback,
    },
    /// `AutomationNotification` events (`IUIAutomation5`).
    Notifications {
        /// Called for each notification.
        callback: NotificationCallback,
    },
    /// Several automation events through one handler, such as a text
    /// control's caret and text changes.
    Events {
        /// The events to watch.
        events: Vec<UIA_EVENT_ID>,
        /// Called for each event, with its id.
        callback: EventCallback,
    },
    /// Active text position changes (`IUIAutomation6`).
    ActiveTextPosition {
        /// Called for each change.
        callback: ActiveTextPositionCallback,
    },
    /// Focus changes anywhere on the desktop. Not part of the event handler
    /// groups: the handler is registered on the registering thread's client
    /// itself, as NVDA registers its focus handler on the client that holds
    /// its global group (`_registerGlobalEventHandlers`), and in NVDA's
    /// order: over the desktop, its root element fetched first, then the
    /// focus handler, then the group on that root. Windows Terminal's XAML
    /// raises some focus events from a second identity of the focused
    /// control (runtime ids starting 14, not 42), and UIA delivers those to
    /// a client whose focus handler is alone, or registered after its
    /// group, but not to one whose focus handler came first (measured
    /// 2026-10-12).
    Focus {
        /// Called for each focus change.
        callback: FocusCallback,
    },
}

/// One [`Subscription`] of a registration, with the properties each of its
/// events' elements arrives with.
#[derive(Clone)]
pub struct Part {
    /// What the part listens for.
    pub(super) subscription: Subscription,
    /// The properties each event's element arrives with: the part's handler
    /// is added to its group with a cache request of exactly these.
    pub(super) properties: Arc<[UIA_PROPERTY_ID]>,
}

impl Part {
    /// A part whose events' elements arrive with
    /// `properties` cached, each property by UI Automation's id, for a
    /// caller that reads its elements by those ids ([`crate::ById`]).
    #[must_use]
    pub fn by_ids(subscription: Subscription, properties: &[i32]) -> Self {
        Self {
            subscription,
            properties: properties.iter().map(|id| UIA_PROPERTY_ID(*id)).collect(),
        }
    }
}
