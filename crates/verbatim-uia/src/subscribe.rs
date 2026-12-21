//! UIA event subscriptions: property changes, automation events (an element
//! selected, a menu opened), notifications, and active text position
//! changes, over a [`Scope`] that can be moved later.
//!
//! Every [`Registration`] in a process is made by one thread, the
//! registering thread, with one client: the thread, its client, and its
//! place in COM's multithreaded apartment are created on the process's
//! first registration, and every registration's adds, removes, moves, and
//! closes are made there, in the order they are asked for. Microsoft's
//! guidance for UIA clients asks for this: a client should not add or
//! remove event handlers from several threads at once, since unexpected
//! behavior can result
//! (<https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-threading>).
//! What a registration registers, its handlers, groups, and the elements
//! they are on, is its own. A registration registers its subscriptions as
//! one event handler group (`IUIAutomationEventHandlerGroup`): the handlers
//! are added to the group, which is local, and the group is registered on
//! each element of the scope in one `AddEventHandlerGroup` call, as NVDA
//! registers its handlers. A registration has two such groups, as NVDA has
//! two local groups (`UIAHandler/__init__.py`,
//! `_createLocalEventHandlerGroup`): the base group, and the extended
//! group, which also holds the parts marked [`Part::extended`]; and a
//! third, the extended group without the parts marked
//! [`Part::text_events`], for an element whose text and caret changes
//! reach the caller another way; and a fourth, the value group, which holds
//! only the parts marked [`Part::value_only`], for an element only whose
//! value changes the caller follows, such as a focus's parent. Each group
//! is built once per
//! registration, on first need, and every handler in it is added with its
//! own part's cache request, so the element each event brings arrives with
//! that part's properties prefetched and the callback reads them without a
//! cross-process call. UIA calls the handlers on threads of its own.
//!
//! A registration is held either by the value the caller keeps
//! ([`Registration::with_parts`]), which closes it when dropped, or by the
//! registering thread under the caller's key ([`Registration::open`]),
//! which only a close by that key, or by every key, ends.
//!
//! Moving a registration ([`Registration::retarget`],
//! [`Registration::retarget_to`]) is made on the registering thread, so the
//! caller never waits for its calls. A callback must never wait on any
//! registration's moves, since UIA runs some on the registering thread itself,
//! inside a registration. A removal does not wait for the running callbacks of
//! what it removes (`uia-facts/a-client-processs-events-run-on-one-worker`,
//! `removal`), so one may still run once its registration is closed. A move adds the chosen group to each element of
//! the new scope that does not already have it, then removes from each
//! element that is no longer in the scope the group added there
//! (`RemoveEventHandlerGroup`), as NVDA adds its group to a new focus and
//! removes it from the old one (`UIAHandler/__init__.py`,
//! `addLocalEventHandlerGroupToElement` and
//! `removeLocalEventHandlerGroupFromElement`). An element that already has
//! the chosen group, the same element by `CompareElements`, keeps it, and no
//! call is made for it. Every move is logged as routine detail, with the
//! elements it moves from and to, by runtime id, or, when a newer move of
//! the same registration queued behind it makes it unneeded, that it was
//! skipped and for which move; and each call a move or a close makes with
//! its result and the time it took, as handled when that passed UIA's
//! connection timeout ([`crate::UIA_CONNECTION_TIMEOUT`]) or when a removal
//! failed, whatever its time, since what it leaves live goes on
//! delivering.
//! [`Registration::settle`] waits for every move asked for so far to be
//! made, for a caller that measures what the moves cost the application.
//! Closing or dropping a registration removes what it registered, each
//! removal tried once: a group or focus handler whose removal fails, in a
//! move or in the close, stays recorded as live, and a group a move
//! failed to remove is tried again at the close, but one whose removal
//! fails at the close stays live on the shared client, still calling the
//! closed registration's callbacks, until the registering thread ends, as
//! does a focus handler of a registration whose setting up failed after
//! it was added, if its removal fails. Whether the close's second try at a
//! group can succeed is not tested.
//! `RemoveAllEventHandlers` is called only then, once the process has
//! finished with UIA ([`crate::release_mta_usage`]), and removes it.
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
pub use registration::{Keyed, Registration};
pub use subscription::{Group, LISTENER_EVENTS, Part, Scope, Subscription, followed_properties};
pub(crate) use thread::end_registering_thread;
#[cfg(feature = "faults")]
pub use thread::kept_for_tests;
pub use thread::{Reply, Work, registering_thread_runs, start_registering_thread};

/// Invoked on a UIA callback thread for a property change, with the cached
/// element and the changed property id.
pub type PropertyCallback<E = IUIAutomationElement> = Arc<dyn Fn(&E, i32) + Send + Sync>;

/// Invoked on a UIA callback thread for a property change, with the cached
/// element, the changed property id, and the new value UIA delivers with
/// the event, which [`PropertyCallback`] leaves out.
pub type PropertyValueCallback<E = IUIAutomationElement> =
    Arc<dyn Fn(&E, i32, &VARIANT) + Send + Sync>;

/// Invoked on a UIA callback thread for a change to an element's structure,
/// with the cached element and the kind of change.
pub type StructureCallback<E = IUIAutomationElement> =
    Arc<dyn Fn(&E, StructureChangeType) + Send + Sync>;

/// Invoked on a UIA callback thread for an automation event, with the cached
/// element that raised it.
pub type ElementCallback<E = IUIAutomationElement> = Arc<dyn Fn(&E) + Send + Sync>;

/// Invoked on a UIA callback thread for one of several automation events,
/// with the cached element that raised it and the event's id.
pub type EventCallback<E = IUIAutomationElement> = Arc<dyn Fn(&E, i32) + Send + Sync>;

/// Invoked on a UIA callback thread for a notification: the raising element,
/// the kind and processing hint, and the optional display string and
/// activity id.
pub type NotificationCallback<E = IUIAutomationElement> = Arc<
    dyn Fn(&E, NotificationKind, NotificationProcessing, Option<String>, Option<String>)
        + Send
        + Sync,
>;

/// Invoked on a UIA callback thread when a text control's active position
/// changed (`IUIAutomation6`'s active text position changed event, raised
/// when the application moves the place being read without moving the
/// caret, such as scrolling to an in-page link's target), with the cached
/// element and the range that is now active, when the event carries one.
pub type ActiveTextPositionCallback<E = IUIAutomationElement> =
    Arc<dyn Fn(&E, Option<&IUIAutomationTextRange>) + Send + Sync>;

#[cfg(test)]
mod tests;
