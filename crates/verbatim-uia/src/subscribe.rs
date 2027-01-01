//! The process's registering thread, and the UIA event subscriptions of the
//! event recorder and the API matrix ([`Registration`]).
//!
//! Every event handler in a process is added and removed by one thread, the
//! registering thread, started on first use ([`start_registering_thread`]).
//! Microsoft's guidance for UIA clients asks for this: a client should not
//! add or remove event handlers from several threads at once, since
//! unexpected behavior can result
//! (<https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-threading>).
//!
//! The readers use only the thread and the handlers. Which events
//! they register for, on the desktop and on a followed focus, is the
//! protocol's to say ([`verbatim_protocol::peer::tell::event_source`]), and a
//! change to what a reader hears is made there. `verbatim-reader-process`'s `Registrar`
//! (`verbatim_reader_process::registration`) registers them: it makes its calls
//! on this thread ([`Registration::run_queued`]) through
//! [`crate::HandlerGroup`] and [`crate::FocusHandle`], with a client of its
//! own.
//!
//! The rest of this module is [`Registration`]: property changes, automation
//! events, notifications and active text position changes over a [`Scope`]
//! that can be moved later. Registrations share the thread's one client, and
//! every registration's adds, removes, moves, and closes are made in the
//! order they are asked for. A registration registers its subscriptions as
//! one event handler group (`IUIAutomationEventHandlerGroup`): the handlers
//! are added to the group, which is local, and the group is registered on
//! each element of the scope in one `AddEventHandlerGroup` call, as NVDA
//! registers its handlers. The group is built once for each tree scope, on
//! first need, and every handler in it is added with its own part's cache
//! request, so the element each event brings arrives with that part's
//! properties prefetched and the callback reads them without a cross-process
//! call. UIA calls the handlers on threads of its own.
//!
//! A registration is held by the value the caller keeps
//! ([`Registration::with_parts`]), which closes it when dropped.
//!
//! Moving a registration ([`Registration::retarget`]) is made on the
//! registering thread, so the caller never waits for its calls. A callback
//! must never wait on any registration's moves, since UIA runs some on the
//! registering thread itself, inside a registration. A removal does not wait
//! for the running callbacks of what it removes
//! (`uia-facts/a-client-processs-events-run-on-one-worker`, `removal`), so
//! one may still run once its registration is closed. A move adds the group
//! to each element of the new scope that does not already have it, then
//! removes from each element that is no longer in the scope the group added
//! there (`RemoveEventHandlerGroup`), as NVDA adds its group to a new focus
//! and removes it from the old one (`UIAHandler/__init__.py`,
//! `addLocalEventHandlerGroupToElement` and
//! `removeLocalEventHandlerGroupFromElement`). An element that already has
//! the group, the same element by `CompareElements`, keeps it, and no call is
//! made for it. Every move is logged as routine detail, with the elements it
//! moves from and to, by runtime id, or, when a newer move of the same
//! registration queued behind it makes it unneeded, that it was skipped and
//! for which move; and each call a move or a close makes with its result and
//! the time it took, as handled when that passed UIA's connection timeout
//! ([`crate::UIA_CONNECTION_TIMEOUT`]) or when a removal failed, whatever its
//! time, since what it leaves live goes on delivering.
//! [`Registration::settle`] waits for every move asked for so far to be
//! made. Closing or dropping a registration removes what it registered, each
//! removal tried once: a group or focus handler whose removal fails, in a
//! move or in the close, stays recorded as live, and a group a move failed to
//! remove is tried again at the close, but one whose removal fails at the
//! close stays live on the shared client, still calling the closed
//! registration's callbacks, until the process ends, as does a focus handler
//! of a registration whose setting up failed after it was added, if its
//! removal fails. Whether the close's second try at a group can succeed is
//! not tested.
//!
//! The registering thread runs until the process ends, and nothing it
//! registered is removed for its end. A reader that ends removes its own
//! registrations first (the `Registrar`'s `end`).
//!
//! No call is given a deadline or abandoned: UIA ends a registration call
//! into an application that does not answer at its connection timeout,
//! and the next move waits for it.

mod follower;
mod handler;
mod handlers;
mod registration;
mod subscription;
mod thread;

use std::sync::Arc;

use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationTextRange, NotificationKind, NotificationProcessing,
    StructureChangeType,
};

pub(crate) use handler::add_to_group;
pub use handlers::{IPropertyChangedHandler, IPropertyChangedHandler_Impl};
pub use registration::Registration;
pub use subscription::{Part, Scope, Subscription, followed_properties};
pub use thread::{Work, start_registering_thread};

/// Invoked on a UIA callback thread for a property change, with the cached
/// element and the changed property id.
pub type PropertyCallback = Arc<dyn Fn(&IUIAutomationElement, i32) + Send + Sync>;

/// Invoked on a UIA callback thread for a property change, with the cached
/// element, the changed property id, and the new value UIA delivers with
/// the event, which [`PropertyCallback`] leaves out.
pub type PropertyValueCallback = Arc<dyn Fn(&IUIAutomationElement, i32, &VARIANT) + Send + Sync>;

/// Invoked on a UIA callback thread for a change to an element's structure,
/// with the cached element and the kind of change.
pub type StructureCallback = Arc<dyn Fn(&IUIAutomationElement, StructureChangeType) + Send + Sync>;

/// Invoked on a UIA callback thread for an automation event, with the cached
/// element that raised it.
pub type ElementCallback = Arc<dyn Fn(&IUIAutomationElement) + Send + Sync>;

/// Invoked on a UIA callback thread for one of several automation events,
/// with the cached element that raised it and the event's id.
pub type EventCallback = Arc<dyn Fn(&IUIAutomationElement, i32) + Send + Sync>;

/// Invoked on a UIA callback thread for a notification: the raising element,
/// the kind and processing hint, and the optional display string and
/// activity id.
pub type NotificationCallback = Arc<
    dyn Fn(
            &IUIAutomationElement,
            NotificationKind,
            NotificationProcessing,
            Option<String>,
            Option<String>,
        ) + Send
        + Sync,
>;

/// Invoked on a UIA callback thread when a text control's active position
/// changed (`IUIAutomation6`'s active text position changed event, raised
/// when the application moves the place being read without moving the
/// caret, such as scrolling to an in-page link's target), with the cached
/// element and the range that is now active, when the event carries one.
pub type ActiveTextPositionCallback =
    Arc<dyn Fn(&IUIAutomationElement, Option<&IUIAutomationTextRange>) + Send + Sync>;

#[cfg(test)]
mod tests;
