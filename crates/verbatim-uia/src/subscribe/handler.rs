//! The handler each subscription registers, and its registration with the group.

use std::sync::Arc;

use windows::Win32::UI::Accessibility::{
    IUIAutomationActiveTextPositionChangedEventHandler, IUIAutomationCacheRequest,
    IUIAutomationEventHandler, IUIAutomationEventHandlerGroup,
    IUIAutomationFocusChangedEventHandler, IUIAutomationNotificationEventHandler,
    IUIAutomationPropertyChangedEventHandler, IUIAutomationStructureChangedEventHandler, TreeScope,
    UIA_EVENT_ID, UIA_PROPERTY_ID,
};
use windows_core::Interface as _;

use verbatim_windows_calls::failure::Call;

use super::handlers;
use super::subscription::Subscription;
use crate::com::Called as _;
use crate::focus::FocusHandler;

/// The handler object for a subscription.
pub(super) enum Handler {
    Properties(handlers::IPropertyChangedHandler, Vec<UIA_PROPERTY_ID>),
    Structure(IUIAutomationStructureChangedEventHandler),
    Event(IUIAutomationEventHandler, UIA_EVENT_ID),
    Events(IUIAutomationEventHandler, Vec<UIA_EVENT_ID>),
    Notifications(IUIAutomationNotificationEventHandler),
    ActiveTextPosition(IUIAutomationActiveTextPositionChangedEventHandler),
    Focus(IUIAutomationFocusChangedEventHandler),
}

impl Handler {
    /// The handler for `subscription`, made for registration
    /// `registration`.
    pub(super) fn of(subscription: Subscription, registration: u64) -> Self {
        match subscription {
            Subscription::Properties {
                properties,
                callback,
            } => Self::Properties(
                handlers::PropertyHandler {
                    callback,
                    registration,
                }
                .into(),
                properties,
            ),
            Subscription::PropertyValues {
                properties,
                callback,
            } => Self::Properties(
                handlers::PropertyValueHandler {
                    callback,
                    registration,
                }
                .into(),
                properties,
            ),
            Subscription::Structure { callback } => Self::Structure(
                handlers::StructureHandler {
                    callback,
                    registration,
                }
                .into(),
            ),
            Subscription::Event { event, callback } => Self::Event(
                handlers::EventHandler {
                    callback: Arc::new(move |element, _| callback(element)),
                    registration,
                }
                .into(),
                event,
            ),
            Subscription::Events { events, callback } => Self::Events(
                handlers::EventHandler {
                    callback,
                    registration,
                }
                .into(),
                events,
            ),
            Subscription::Notifications { callback } => Self::Notifications(
                handlers::NotificationHandler {
                    callback,
                    registration,
                }
                .into(),
            ),
            Subscription::ActiveTextPosition { callback } => Self::ActiveTextPosition(
                handlers::ActiveTextPositionHandler {
                    callback,
                    registration,
                }
                .into(),
            ),
            Subscription::Focus { callback } => Self::Focus(
                FocusHandler {
                    callback,
                    registration,
                }
                .into(),
            ),
        }
    }

    /// Adds this handler to `group`, listening over `tree_scope` with
    /// `cache`. Local: nothing is registered until the group is.
    pub(super) fn add_to(
        &self,
        group: &IUIAutomationEventHandlerGroup,
        tree_scope: TreeScope,
        cache: &IUIAutomationCacheRequest,
    ) -> Call<()> {
        let added = match self {
            Self::Properties(handler, properties) => {
                // The same interface by its id, under the `windows` crate's name.
                let handler: IUIAutomationPropertyChangedEventHandler = handler.cast().called()?;
                // SAFETY: the group, cache, and handler are live and owned by
                // this thread; the property slice outlives the call.
                unsafe {
                    group.AddPropertyChangedEventHandler(tree_scope, cache, &handler, properties)
                }
            }
            // SAFETY: as above.
            Self::Structure(handler) => unsafe {
                group.AddStructureChangedEventHandler(tree_scope, cache, handler)
            },
            // SAFETY: as above.
            Self::Event(handler, event) => unsafe {
                group.AddAutomationEventHandler(*event, tree_scope, cache, handler)
            },
            Self::Events(handler, events) => events.iter().try_for_each(|event| {
                // SAFETY: as above.
                unsafe { group.AddAutomationEventHandler(*event, tree_scope, cache, handler) }
            }),
            // SAFETY: as above.
            Self::Notifications(handler) => unsafe {
                group.AddNotificationEventHandler(tree_scope, cache, handler)
            },
            // SAFETY: as above.
            Self::ActiveTextPosition(handler) => unsafe {
                group.AddActiveTextPositionChangedEventHandler(tree_scope, cache, handler)
            },
            // Registered on the client, not in a group.
            Self::Focus(_) => Ok(()),
        };
        added.called()
    }
}

/// Adds to `group` a handler of `subscription` for `registration`, over
/// `tree_scope` with `cache`, for a caller that keeps its groups itself
/// ([`crate::HandlerGroup`]). Local.
pub(crate) fn add_to_group(
    group: &IUIAutomationEventHandlerGroup,
    subscription: Subscription,
    tree_scope: TreeScope,
    cache: &IUIAutomationCacheRequest,
    registration: u64,
) -> Call<()> {
    Handler::of(subscription, registration).add_to(group, tree_scope, cache)
}
