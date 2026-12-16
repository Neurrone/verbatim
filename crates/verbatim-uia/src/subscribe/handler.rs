//! The handler each subscription registers, and its registration with the group.

use std::sync::Arc;
use std::sync::atomic::AtomicU32;

use windows::Win32::UI::Accessibility::{
    IUIAutomationActiveTextPositionChangedEventHandler, IUIAutomationCacheRequest,
    IUIAutomationEventHandler, IUIAutomationEventHandlerGroup,
    IUIAutomationFocusChangedEventHandler, IUIAutomationNotificationEventHandler,
    IUIAutomationPropertyChangedEventHandler, IUIAutomationStructureChangedEventHandler, TreeScope,
    UIA_EVENT_ID, UIA_PROPERTY_ID,
};

use verbatim_windows_calls::failure::Call;

use super::handlers;
use super::subscription::Subscription;
use super::thread::counted;
use crate::com::Called as _;
use crate::focus::FocusHandler;

/// The handler object for a subscription.
pub(super) enum Handler {
    Properties(
        IUIAutomationPropertyChangedEventHandler,
        Vec<UIA_PROPERTY_ID>,
    ),
    Structure(IUIAutomationStructureChangedEventHandler),
    Event(IUIAutomationEventHandler, UIA_EVENT_ID),
    Events(IUIAutomationEventHandler, Vec<UIA_EVENT_ID>),
    Notifications(IUIAutomationNotificationEventHandler),
    ActiveTextPosition(IUIAutomationActiveTextPositionChangedEventHandler),
    Focus(IUIAutomationFocusChangedEventHandler),
}

impl Handler {
    /// The handler for `subscription`, made for registration
    /// `registration`. The failed cached reads each callback makes on UIA's
    /// thread are added to `failed_reads`.
    pub(super) fn of(
        subscription: Subscription,
        registration: u64,
        failed_reads: &Arc<AtomicU32>,
    ) -> Self {
        let failed_reads = Arc::clone(failed_reads);
        match subscription {
            Subscription::Properties {
                properties,
                callback,
            } => Self::Properties(
                handlers::PropertyHandler {
                    registration,
                    callback: Arc::new(move |element, property| {
                        counted(&failed_reads, || callback(element, property));
                    }),
                }
                .into(),
                properties,
            ),
            Subscription::PropertyValues {
                properties,
                callback,
            } => Self::Properties(
                handlers::PropertyValueHandler {
                    registration,
                    callback: Arc::new(move |element, property, value| {
                        counted(&failed_reads, || callback(element, property, value));
                    }),
                }
                .into(),
                properties,
            ),
            Subscription::Structure { callback } => Self::Structure(
                handlers::StructureHandler {
                    registration,
                    callback: Arc::new(move |element, change| {
                        counted(&failed_reads, || callback(element, change));
                    }),
                }
                .into(),
            ),
            Subscription::Event { event, callback } => Self::Event(
                handlers::EventHandler {
                    registration,
                    callback: Arc::new(move |element, _| {
                        counted(&failed_reads, || callback(element));
                    }),
                }
                .into(),
                event,
            ),
            Subscription::Events { events, callback } => Self::Events(
                handlers::EventHandler {
                    registration,
                    callback: Arc::new(move |element, event| {
                        counted(&failed_reads, || callback(element, event));
                    }),
                }
                .into(),
                events,
            ),
            Subscription::Notifications { callback } => Self::Notifications(
                handlers::NotificationHandler {
                    registration,
                    callback: Arc::new(move |element, kind, processing, display, activity| {
                        counted(&failed_reads, || {
                            callback(element, kind, processing, display, activity);
                        });
                    }),
                }
                .into(),
            ),
            Subscription::ActiveTextPosition { callback } => Self::ActiveTextPosition(
                handlers::ActiveTextPositionHandler {
                    registration,
                    callback: Arc::new(move |element, range| {
                        counted(&failed_reads, || callback(element, range));
                    }),
                }
                .into(),
            ),
            Subscription::Focus { callback } => Self::Focus(
                FocusHandler {
                    registration,
                    callback: Arc::new(move |element| {
                        counted(&failed_reads, || callback(element));
                    }),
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
            // SAFETY: the group, cache, and handler are live and owned by
            // this thread; the property slice outlives the call.
            Self::Properties(handler, properties) => unsafe {
                group.AddPropertyChangedEventHandler(tree_scope, cache, handler, properties)
            },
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
/// ([`crate::HandlerGroup`]). Local. The failed cached reads its callbacks
/// make are counted for no registration of this thread's, so they are
/// counted nowhere.
pub(crate) fn add_to_group(
    group: &IUIAutomationEventHandlerGroup,
    subscription: Subscription,
    tree_scope: TreeScope,
    cache: &IUIAutomationCacheRequest,
    registration: u64,
) -> Call<()> {
    let uncounted = Arc::new(AtomicU32::new(0));
    Handler::of(subscription, registration, &uncounted).add_to(group, tree_scope, cache)
}
