//! What is registered: each subscription with its scope, and the groups a
//! registration's parts make.

use std::sync::Arc;

use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, UIA_ControllerForPropertyId, UIA_EVENT_ID,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_HelpTextPropertyId,
    UIA_IsEnabledPropertyId, UIA_MenuOpenedEventId, UIA_NamePropertyId, UIA_NotificationEventId,
    UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_RangeValueValuePropertyId,
    UIA_SelectionItem_ElementSelectedEventId, UIA_ToggleToggleStatePropertyId,
    UIA_ValueValuePropertyId, UIA_Window_WindowOpenedEventId,
};
use windows::core::AgileReference;

use super::{
    ActiveTextPositionCallback, ElementCallback, EventCallback, NotificationCallback,
    PropertyCallback, PropertyValueCallback, StructureCallback,
};
use crate::focus::FocusCallback;
use crate::shape::{Cached, Ungated, delivered};

/// The properties an outpost follows on the focus, and only there: name,
/// value (of the `Value` or the `RangeValue` pattern), the state-bearing
/// toggle, enabled, and expand/collapse properties, the help text (a
/// description change), and the `ControllerFor` relation (suggestions
/// opened or closed), as NVDA's local group follows them
/// (`localEventHandlerGroupUIAPropertyIds`, `UIAHandler/__init__.py` 247).
/// NVDA follows the range value desktop-wide instead, for progress bars
/// anywhere, and the item status too, which only its app modules act on.
pub const FOCUS_PROPERTIES: [UIA_PROPERTY_ID; 8] = [
    UIA_NamePropertyId,
    UIA_ValueValuePropertyId,
    UIA_RangeValueValuePropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_IsEnabledPropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_HelpTextPropertyId,
    UIA_ControllerForPropertyId,
];

/// The automation events the focus listener subscribes to desktop-wide:
/// a selected item, a menu opened, a notification and a window opened.
/// UIA's proxies are told not to raise them from `WinEvent`s
/// (`proxy::ignore_win_events`), as NVDA builds its ignore map from its
/// one event table (`UIAHandler/__init__.py` 291 to 295).
pub const LISTENER_EVENTS: [UIA_EVENT_ID; 4] = [
    UIA_SelectionItem_ElementSelectedEventId,
    UIA_MenuOpenedEventId,
    UIA_NotificationEventId,
    UIA_Window_WindowOpenedEventId,
];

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

/// Which of a registration's event handler groups the elements of its
/// scope are given, as NVDA gives a focus one of its two local groups
/// (`UIAHandler/__init__.py`, `addLocalEventHandlerGroupToElement`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Group {
    /// Every part not marked [`Part::extended`].
    #[default]
    Base,
    /// Every part.
    Extended,
    /// Every part but those marked [`Part::text_events`]: for an element
    /// whose text and caret changes the caller learns of another way, so
    /// UIA is not asked to deliver them.
    ExtendedWithoutTextEvents,
    /// Only the parts marked [`Part::value_only`], which no other group
    /// holds: for an element only whose value changes the caller follows.
    Value,
}

/// Which of a registration's groups hold a part: its marks, which mean
/// something only for a part the groups share, so a part kept for
/// [`Group::Value`] alone carries none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Holders {
    /// Shared by the groups other than [`Group::Value`].
    Shared {
        /// Only the extended groups ([`Group::Extended`] and
        /// [`Group::ExtendedWithoutTextEvents`]) hold it; otherwise
        /// [`Group::Base`] does too.
        extended_only: bool,
        /// It delivers text or caret changes, which
        /// [`Group::ExtendedWithoutTextEvents`] leaves out.
        text_events: bool,
    },
    /// Only [`Group::Value`] holds it.
    ValueAlone,
}

impl Group {
    /// Whether this group holds a part held by `holders`.
    pub(super) fn holds(self, holders: Holders) -> bool {
        match (self, holders) {
            (Group::Value, holders) => holders == Holders::ValueAlone,
            (_, Holders::ValueAlone) => false,
            (Group::Base, Holders::Shared { extended_only, .. }) => !extended_only,
            (Group::Extended, Holders::Shared { .. }) => true,
            (Group::ExtendedWithoutTextEvents, Holders::Shared { text_events, .. }) => !text_events,
        }
    }
}

/// What a registration listens for. Its callbacks receive each event's
/// element as `E`: the raw element, or for a part made with
/// [`Part::shaped`] the element as its shape.
#[derive(Clone)]
pub enum Subscription<E = IUIAutomationElement> {
    /// Changes to these properties.
    Properties {
        /// The properties to watch.
        properties: Vec<UIA_PROPERTY_ID>,
        /// Called for each change.
        callback: PropertyCallback<E>,
    },
    /// Changes to these properties, with the new value of each, for a
    /// caller that records it (`verbatim-event-record`).
    PropertyValues {
        /// The properties to watch.
        properties: Vec<UIA_PROPERTY_ID>,
        /// Called for each change.
        callback: PropertyValueCallback<E>,
    },
    /// Changes to the structure of the tree under the scope, for a caller
    /// that records it (`verbatim-event-record`).
    Structure {
        /// Called for each change.
        callback: StructureCallback<E>,
    },
    /// An automation event, such as `SelectionItem_ElementSelected` or
    /// `MenuOpened`.
    Event {
        /// The event to watch.
        event: UIA_EVENT_ID,
        /// Called for each event.
        callback: ElementCallback<E>,
    },
    /// `AutomationNotification` events (`IUIAutomation5`).
    Notifications {
        /// Called for each notification.
        callback: NotificationCallback<E>,
    },
    /// Several automation events through one handler, such as a text
    /// control's caret and text changes.
    Events {
        /// The events to watch.
        events: Vec<UIA_EVENT_ID>,
        /// Called for each event, with its id.
        callback: EventCallback<E>,
    },
    /// Active text position changes (`IUIAutomation6`).
    ActiveTextPosition {
        /// Called for each change.
        callback: ActiveTextPositionCallback<E>,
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
    /// 2026-10-12, `books/dev/src/reference/crates/verbatim-uia.md`, "Event registrations").
    Focus {
        /// Called for each focus change.
        callback: FocusCallback<E>,
    },
}

impl<S: Ungated> Subscription<Cached<S>> {
    /// The subscription with callbacks that receive the raw element, each
    /// wrapping it as the [`Cached<S>`] UIA filled it as.
    fn erase(self) -> Subscription {
        match self {
            Self::Properties {
                properties,
                callback,
            } => Subscription::Properties {
                properties,
                callback: Arc::new(move |element, property| {
                    callback(&delivered::<S>(element), property);
                }),
            },
            Self::PropertyValues {
                properties,
                callback,
            } => Subscription::PropertyValues {
                properties,
                callback: Arc::new(move |element, property, value| {
                    callback(&delivered::<S>(element), property, value);
                }),
            },
            Self::Structure { callback } => Subscription::Structure {
                callback: Arc::new(move |element, change| {
                    callback(&delivered::<S>(element), change);
                }),
            },
            Self::Event { event, callback } => Subscription::Event {
                event,
                callback: Arc::new(move |element| callback(&delivered::<S>(element))),
            },
            Self::Notifications { callback } => Subscription::Notifications {
                callback: Arc::new(move |element, kind, processing, display, activity| {
                    callback(
                        &delivered::<S>(element),
                        kind,
                        processing,
                        display,
                        activity,
                    );
                }),
            },
            Self::Events { events, callback } => Subscription::Events {
                events,
                callback: Arc::new(move |element, event| {
                    callback(&delivered::<S>(element), event);
                }),
            },
            Self::ActiveTextPosition { callback } => Subscription::ActiveTextPosition {
                callback: Arc::new(move |element, range| {
                    callback(&delivered::<S>(element), range);
                }),
            },
            Self::Focus { callback } => Subscription::Focus {
                callback: Arc::new(move |element| callback(&delivered::<S>(element))),
            },
        }
    }
}

/// One [`Subscription`] of a registration, with the properties each of its
/// events' elements arrives with, and which of the registration's groups
/// hold it.
#[derive(Clone)]
pub struct Part {
    /// What the part listens for.
    pub(super) subscription: Subscription,
    /// The properties each event's element arrives with: the part's handler
    /// is added to its group with a cache request of exactly these.
    pub(super) properties: Arc<[UIA_PROPERTY_ID]>,
    /// Which groups hold the part.
    pub(super) holders: Holders,
    /// The patterns the cache request also holds, such as the Text
    /// pattern [`crate::ListenerEvent`] prefetches, as NVDA's base cache
    /// request holds it.
    pub(super) patterns: &'static [UIA_PATTERN_ID],
}

impl Part {
    /// A part every group holds for shape `S`: each event's element arrives
    /// with `S`'s request filled, and the subscription's callbacks receive
    /// it as a [`Cached<S>`] (`books/dev/src/explanation/design/uia-shapes.md`).
    #[must_use]
    pub fn shaped<S: Ungated>(subscription: Subscription<Cached<S>>) -> Self {
        Self {
            subscription: subscription.erase(),
            properties: S::PROPERTIES.into(),
            holders: Holders::Shared {
                extended_only: false,
                text_events: false,
            },
            patterns: S::PATTERNS,
        }
    }

    /// A part every group holds, whose events' elements arrive with
    /// `properties` cached, each property by UI Automation's id, for a
    /// caller that reads its elements by those ids (`crate::ById`), such as
    /// the rewrite's readers, whose event kinds choose what is cached.
    #[must_use]
    pub fn by_ids(subscription: Subscription, properties: &[i32]) -> Self {
        Self {
            subscription,
            properties: properties.iter().map(|id| UIA_PROPERTY_ID(*id)).collect(),
            holders: Holders::Shared {
                extended_only: false,
                text_events: false,
            },
            patterns: &[],
        }
    }

    /// The part, held only by the extended groups. A part held by
    /// [`Group::Value`] alone ([`Part::value_only`]) stays so.
    #[must_use]
    pub fn extended(self) -> Self {
        self.shared(|extended_only, _| *extended_only = true)
    }

    /// The part, marked as one that delivers text or caret changes, which
    /// [`Group::ExtendedWithoutTextEvents`] leaves out. A part held by
    /// [`Group::Value`] alone ([`Part::value_only`]) stays so.
    #[must_use]
    pub fn text_events(self) -> Self {
        self.shared(|_, text_events| *text_events = true)
    }

    /// The part, held by [`Group::Value`] alone, as one that delivers the
    /// value changes of an element only whose value changes are followed.
    #[must_use]
    pub fn value_only(self) -> Self {
        Self {
            holders: Holders::ValueAlone,
            ..self
        }
    }

    /// The part with `mark` applied to the marks of a shared part.
    fn shared(mut self, mark: impl FnOnce(&mut bool, &mut bool)) -> Self {
        if let Holders::Shared {
            extended_only,
            text_events,
        } = &mut self.holders
        {
            mark(extended_only, text_events);
        }
        self
    }
}
