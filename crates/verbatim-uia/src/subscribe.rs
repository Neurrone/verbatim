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
//! caller never waits: removing a UIA handler waits for its running
//! callbacks to finish, which is why callbacks must never wait on any
//! registration's moves. A move adds the chosen group to each element of
//! the new scope that does not already have it, then removes from each
//! element that is no longer in the scope the group added there
//! (`RemoveEventHandlerGroup`), as NVDA adds its group to a new focus and
//! removes it from the old one (`UIAHandler/__init__.py`,
//! `addLocalEventHandlerGroupToElement` and
//! `removeLocalEventHandlerGroupFromElement`). An element that already has
//! the chosen group, the same element by `CompareElements`, keeps it, and no
//! call is made for it. Every move is logged at debug level, with the
//! elements it moves from and to, by runtime id, or, when a newer move of
//! the same registration queued behind it makes it unneeded, that it was
//! skipped and for which move; and each call a move or a close makes with
//! its result and the time it took, at warn level when that passed UIA's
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
//! group can succeed is not tested (`books/dev/src/reference/uia-bugs.md`, "A registration
//! that times out reports success").
//! `RemoveAllEventHandlers` is called only then, once the process has
//! finished with UIA ([`crate::release_mta_usage`]), and removes it.
//!
//! No call is given a deadline or abandoned: UIA ends a registration call
//! into an application that does not answer at its connection timeout
//! (`books/dev/src/reference/uia-bugs.md`, "A registration that times out reports success"),
//! and the next move waits for it.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Variant::VARIANT;

use windows::Win32::UI::Accessibility::{
    IUIAutomation6, IUIAutomationActiveTextPositionChangedEventHandler, IUIAutomationCacheRequest,
    IUIAutomationElement, IUIAutomationEventHandler, IUIAutomationEventHandlerGroup,
    IUIAutomationFocusChangedEventHandler, IUIAutomationNotificationEventHandler,
    IUIAutomationPropertyChangedEventHandler, IUIAutomationStructureChangedEventHandler,
    IUIAutomationTextRange, NotificationKind, NotificationProcessing, StructureChangeType,
    TreeScope, TreeScope_Element, TreeScope_Subtree, UIA_ControllerForPropertyId, UIA_EVENT_ID,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_HelpTextPropertyId,
    UIA_IsEnabledPropertyId, UIA_MenuOpenedEventId, UIA_NamePropertyId, UIA_NotificationEventId,
    UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_RangeValueValuePropertyId,
    UIA_SelectionItem_ElementSelectedEventId, UIA_ToggleToggleStatePropertyId,
    UIA_ValueValuePropertyId, UIA_Window_WindowOpenedEventId,
};
use windows::core::AgileReference;
use windows_core::Interface;

use crate::client::Uia;
use crate::focus::{FocusCallback, FocusHandler};
use crate::shape::{Cached, Ungated, delivered};
use verbatim_win32::held_locks::CheckedLock;
use verbatim_win32::threads::{MayBlock, Mta};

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
enum Holders {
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
    fn holds(self, holders: Holders) -> bool {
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
    subscription: Subscription,
    /// The properties each event's element arrives with: the part's handler
    /// is added to its group with a cache request of exactly these.
    properties: Arc<[UIA_PROPERTY_ID]>,
    /// Which groups hold the part.
    holders: Holders,
    /// The patterns the cache request also holds, such as the Text
    /// pattern [`crate::ListenerEvent`] prefetches, as NVDA's base cache
    /// request holds it.
    patterns: &'static [UIA_PATTERN_ID],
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

/// A live subscription: one or more [`Part`]s registered together as one
/// event handler group, by the process's registering thread. Dropping it
/// unregisters it.
pub struct Registration {
    /// Which of the registering thread's registrations this is.
    id: u64,
    /// The way to the registering thread, until [`Registration::close`]
    /// takes it.
    commands: CheckedLock<Option<mpsc::Sender<Command>>>,
    /// The failed cached reads its callbacks have made, on UIA's threads
    /// ([`crate::calls`]).
    failed_reads: Arc<AtomicU32>,
}

/// Where a registration is asked to listen: a scope, and the group its
/// elements are given; and further elements, each alone, with a group of
/// its own.
#[derive(Clone)]
struct Target {
    scope: Scope,
    group: Group,
    also: Vec<(AgileReference<IUIAutomationElement>, Group)>,
}

/// The id the next registration is given.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// The process's registering thread, from its first use until
/// [`end_registering_thread`].
static REGISTRAR: CheckedLock<Slot> = CheckedLock::new(Slot::Idle);

/// Where the process's registering thread is in its life.
enum Slot {
    /// None runs: the next registration starts one.
    Idle,
    /// It was started, and runs unless it has ended by itself.
    Started(Registrar),
    /// [`end_registering_thread`] waits for it to end, without the slot's
    /// lock, since its end waits for UI Automation's callbacks: nothing is
    /// sent to it, and none is started, until it has ended.
    Ending,
}

/// The process's registering thread, as the registrations reach it.
struct Registrar {
    commands: mpsc::Sender<Command>,
    join: JoinHandle<()>,
}

/// Sends `command` to the process's registering thread, which is started
/// on first use: it joins COM's multithreaded apartment and creates its
/// client before the command is sent, local calls only. The command is sent
/// while the thread's slot is locked, so an end asked for meanwhile
/// ([`end_registering_thread`]) comes after it, never between the start
/// and the command. Returns the way to the thread, for later commands, or
/// why the command was not sent, with the command, so that a caller whose
/// command holds objects of the apartment can keep them from being released
/// on its own thread.
fn send_to_registrar(
    command: Command,
) -> Result<mpsc::Sender<Command>, (windows::core::Error, Box<Command>)> {
    let mut registrar = REGISTRAR.lock();
    let commands = match running_registrar(&mut registrar) {
        Ok(commands) => commands,
        Err(error) => return Err((error, Box::new(command))),
    };
    match commands.send(command) {
        Ok(()) => Ok(commands),
        Err(mpsc::SendError(command)) => Err((ended(), Box::new(command))),
    }
}

/// Starts the process's registering thread, if it does not run, and
/// returns once it has joined the apartment and made its client: for a
/// reader that has it running before its root asks anything of it, so that
/// no registration waits for its start.
///
/// # Errors
///
/// The COM error when the thread or its client cannot be made.
pub fn start_registering_thread() -> windows::core::Result<()> {
    let mut registrar = REGISTRAR.lock();
    running_registrar(&mut registrar).map(drop)
}

/// The way to the running registering thread, started now if it does not
/// run, while its slot is locked.
fn running_registrar(registrar: &mut Slot) -> windows::core::Result<mpsc::Sender<Command>> {
    let commands = match registrar {
        Slot::Started(running) if !running.join.is_finished() => running.commands.clone(),
        Slot::Ending => return Err(ended()),
        Slot::Idle | Slot::Started(_) => {
            let (commands, received) = mpsc::channel::<Command>();
            let (ready_tx, ready) = mpsc::channel::<windows::core::Result<()>>();
            let join = MayBlock::spawn("verbatim-uia-registrations", move |may_block| {
                serve(&ready_tx, &received, may_block);
            })
            .map_err(|e| windows::core::Error::new(E_FAIL, e.to_string()))?;
            match ready.recv() {
                Ok(Ok(())) => {
                    *registrar = Slot::Started(Registrar {
                        commands: commands.clone(),
                        join,
                    });
                    commands
                }
                Ok(Err(error)) => {
                    let _ = join.join();
                    return Err(error);
                }
                Err(mpsc::RecvError) => {
                    let _ = join.join();
                    return Err(ended());
                }
            }
        }
    };
    Ok(commands)
}

/// Whether the process's registering thread runs: started by a
/// registration and not ended since ([`end_registering_thread`]).
#[must_use]
pub fn registering_thread_runs() -> bool {
    let registrar = REGISTRAR.lock();
    matches!(&*registrar, Slot::Started(running) if !running.join.is_finished())
}

/// Ends the process's registering thread, if it runs, and returns once it
/// has ended: every move and close asked for before is made, then
/// everything its client registered is removed (`RemoveAllEventHandlers`,
/// which waits for any callback in progress to return, and the only place
/// that call is made), its objects are released, and it leaves COM's
/// multithreaded apartment. For a process that has finished with UIA for
/// good, which [`crate::release_mta_usage`] says: a registration still
/// open then hears nothing more, and moving, settling, or closing it does
/// nothing. A later registration starts the thread again, but only once
/// this one has ended: until it has, the slot says it is ending, and a
/// registration or release asked for meanwhile is not sent, as to a thread
/// that has ended, so two threads never add and remove handlers at once.
/// The slot's lock is not held while it waits, since the wait lasts as long
/// as a callback in progress.
pub(crate) fn end_registering_thread() {
    let ending = {
        let mut registrar = REGISTRAR.lock();
        match std::mem::replace(&mut *registrar, Slot::Ending) {
            Slot::Started(running) => Some(running),
            // Another end waits for it, or none runs.
            other @ (Slot::Ending | Slot::Idle) => {
                *registrar = other;
                None
            }
        }
    };
    if let Some(Registrar { commands, join }) = ending {
        let _ = commands.send(Command::End);
        drop(commands);
        let _ = join.join();
        *REGISTRAR.lock() = Slot::Idle;
    }
}

thread_local! {
    /// Whether this thread is the registering thread, where a
    /// registration's close cannot wait for the thread's answer.
    static REGISTERING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The error a fault point's call fails with, as a call into an
/// application that failed returns it.
fn failed_call() -> windows::core::Error {
    windows::core::Error::from(E_FAIL)
}

/// How many closed or failed registrations the registering thread keeps
/// because a removal of theirs failed, as it last counted them, for a
/// fault test ([`kept_for_tests`]).
#[cfg(feature = "faults")]
static KEPT: AtomicU32 = AtomicU32::new(0);

/// Notes how many registrations the registering thread keeps, `kept`, for
/// [`kept_for_tests`], before it answers the command that changed it.
fn note_kept(kept: usize) {
    #[cfg(feature = "faults")]
    KEPT.store(u32::try_from(kept).unwrap_or(u32::MAX), Ordering::SeqCst);
    #[cfg(not(feature = "faults"))]
    let _ = kept;
}

/// How many closed or failed registrations the registering thread keeps
/// because a removal of theirs failed, as of its last answer, 0 once it
/// has ended: a desktop-wide focus handler is invisible to an
/// application's own count of the registrations it was advised of.
#[cfg(feature = "faults")]
#[must_use]
pub fn kept_for_tests() -> usize {
    usize::try_from(KEPT.load(Ordering::SeqCst)).unwrap_or(usize::MAX)
}

/// The error for a registering thread that ended before it answered.
fn ended() -> windows::core::Error {
    windows::core::Error::new(
        E_FAIL,
        "the UIA registering thread ended before it answered",
    )
}

impl Registration {
    /// Subscribes to every one of `parts` over `scope`, each with its own
    /// cache request, its elements given the base group ([`Group::Base`]),
    /// returning once registered. A later move can give a scope's elements
    /// the extended group instead ([`retarget_to`](Self::retarget_to)). The
    /// desktop's root is fetched with the first part's cache request.
    ///
    /// The registration is made on the process's registering thread, after
    /// every move and close asked for before it, and this waits for it
    /// however long it takes, with no deadline of its own: UIA ends a
    /// registration on an application that does not answer at its
    /// connection timeout ([`crate::UIA_CONNECTION_TIMEOUT`]; `books/dev/src/reference/uia-bugs.md`,
    /// "A registration that times out reports success"), so a desktop-wide
    /// registration that advises several such applications waits that
    /// long for each. The time it took is logged at debug level, and at
    /// warn level when it passed the connection timeout.
    ///
    /// # Errors
    ///
    /// Returns the COM error if the registering thread's client, a cache
    /// request, or a handler cannot be created. An element of the scope
    /// that cannot be resolved, or on which the group cannot be
    /// registered, is skipped rather than failing the registration.
    pub fn with_parts(parts: Vec<Part>, scope: Scope) -> windows::core::Result<Self> {
        let target = Target {
            scope,
            group: Group::Base,
            also: Vec::new(),
        };
        let to = describe(&target.scope);
        let failed_reads = Arc::new(AtomicU32::new(0));
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let (ready_tx, ready) = mpsc::channel();
        let started = Instant::now();
        let commands = send_to_registrar(Command::Start {
            id,
            parts,
            target,
            failed_reads: Arc::clone(&failed_reads),
            ready: ready_tx,
        })
        .map_err(|(error, _)| error)?;
        let result = ready.recv().unwrap_or_else(|_| Err(ended()));
        let elapsed = started.elapsed();
        let elapsed_ms = elapsed.as_millis();
        if elapsed > crate::UIA_CONNECTION_TIMEOUT {
            tracing::warn!(
                registration = id,
                to,
                result = ?result,
                elapsed_ms,
                "a UIA subscription's first registration took longer than UIA's connection timeout"
            );
        } else {
            tracing::debug!(
                registration = id,
                to,
                result = ?result,
                elapsed_ms,
                "a UIA subscription's first registration"
            );
        }
        result.map(|()| Self {
            id,
            commands: CheckedLock::new(Some(commands)),
            failed_reads,
        })
    }

    /// Moves the subscription to `scope`, its elements given the base group,
    /// without waiting ([`retarget_to`](Self::retarget_to)).
    pub fn retarget(&self, scope: Scope) {
        self.retarget_to(scope, Group::Base);
    }

    /// Moves the subscription to `scope`, its elements given `group`,
    /// without waiting: the registering thread adds the group to each
    /// element of the scope that does not already have it, then removes
    /// from every other element the group added there (module doc), once
    /// it has made everything asked of it before.
    pub fn retarget_to(&self, scope: Scope, group: Group) {
        self.retarget_with(scope, group, Vec::new());
    }

    /// Moves the subscription as [`retarget_to`](Self::retarget_to) does,
    /// and gives each of `also`, an element alone, the group paired with
    /// it, such as
    /// [`Group::Value`] for a focus's parent whose value changes are
    /// followed: one more `AddEventHandlerGroup` call for each
    /// that does not already have its group, and its removal when a later
    /// move leaves it out.
    pub fn retarget_with(
        &self,
        scope: Scope,
        group: Group,
        also: Vec<(AgileReference<IUIAutomationElement>, Group)>,
    ) {
        if let Some(commands) = self.lock().as_ref() {
            let _ = commands.send(Command::Retarget {
                id: self.id,
                target: Target { scope, group, also },
            });
        }
    }

    /// Waits until every move [`retarget`](Self::retarget) was asked for
    /// before this call has been made: the new handlers registered and the
    /// old ones removed, so every call those make into an application has
    /// returned. It waits as long as those calls take, and as long as the
    /// registering thread takes over what other registrations asked of it
    /// before. Returns at once if the registration is closed.
    pub fn settle(&self) {
        let (done_tx, done_rx) = mpsc::channel();
        {
            let commands = self.lock();
            let Some(commands) = commands.as_ref() else {
                return;
            };
            let sent = commands.send(Command::Settle {
                id: self.id,
                done: done_tx,
            });
            if sent.is_err() {
                return;
            }
        }
        // A disconnection means the thread ended, with nothing left to
        // move.
        let _ = done_rx.recv();
    }

    /// The failed cached reads its callbacks have made so far, on every
    /// thread UIA called them on ([`crate::calls`]).
    #[must_use]
    pub fn failed_reads(&self) -> u32 {
        self.failed_reads.load(Ordering::Relaxed)
    }

    /// Ends the subscription: every move already asked for is made, then
    /// the registering thread removes every group it registered for this
    /// registration (`RemoveEventHandlerGroup`) and its focus handler
    /// (`RemoveFocusChangedEventHandler`), each of which waits for any of
    /// its callbacks in progress to return, and releases its objects.
    /// Returns once all of that is done, except on the registering thread
    /// itself, as when the last reference to a registration's owner is
    /// dropped there with another registration's callbacks: the close is
    /// then queued and made after what the thread is doing, without
    /// waiting, since the thread cannot answer itself. Each removal is
    /// tried once; one that fails leaves its group or handler live on the
    /// registering thread's client until the thread ends (module doc).
    /// Moving or settling a closed registration does nothing; closing it
    /// again returns at once. Dropping a registration closes it.
    pub fn close(&self) {
        let Some(commands) = self.lock().take() else {
            return;
        };
        let (done_tx, done_rx) = mpsc::channel();
        let sent = commands.send(Command::Close {
            id: self.id,
            done: done_tx,
        });
        drop(commands);
        if sent.is_ok() && !REGISTERING.with(std::cell::Cell::get) {
            // A disconnection means the thread ended, removing everything.
            let _ = done_rx.recv();
        }
    }

    fn lock(
        &self,
    ) -> verbatim_win32::held_locks::CheckedLockGuard<'_, Option<mpsc::Sender<Command>>> {
        self.commands.lock()
    }

    /// Subscribes to every one of `parts` over `scope`, its elements given
    /// `group`, as [`with_parts`](Self::with_parts) and
    /// [`retarget_to`](Self::retarget_to) do, as the caller's registration
    /// `key`, and returns once registered, as `with_parts` does: the waiting
    /// form of [`open_answering`](Self::open_answering), which says what a
    /// key is.
    ///
    /// # Errors
    ///
    /// As [`with_parts`](Self::with_parts).
    pub fn open(
        key: u64,
        parts: Vec<Part>,
        scope: Scope,
        group: Group,
    ) -> windows::core::Result<()> {
        let (ready_tx, ready) = mpsc::channel();
        let reply = Reply::new(move |result| {
            let _ = ready_tx.send(result);
        });
        let keyed = Keyed {
            parts,
            scope,
            group,
        };
        Self::open_answering(key, move |_, _| Ok(vec![keyed]), reply);
        // The reply answers once, even unmade.
        ready.recv().unwrap_or_else(|mpsc::RecvError| Err(ended()))
    }

    /// Subscribes as the caller's registration `key`, held by the
    /// registering thread rather than by a value the caller keeps, without
    /// waiting: so the caller's thread never waits on a call into an
    /// application, and another thread closes it by its key
    /// ([`close_key`](Self::close_key)). The registering thread runs
    /// `prepare` on itself, after everything asked of it before, which says
    /// what to register: each of its [`Keyed`] is registered as
    /// [`with_parts`](Self::with_parts) and
    /// [`retarget_to`](Self::retarget_to) register, in order, until one
    /// fails. `prepare` holds the objects it registers on until it runs, so
    /// that they are released on the registering thread, never on the
    /// caller's. The thread then answers `reply`, once: with the first
    /// failure, or success. Opening a key open already adds these
    /// registrations under it, ended with the others by its key, as a
    /// follow of several elements registers each.
    ///
    /// When the registering thread does not run and cannot be started, or
    /// has ended, `reply` is answered with why, and `prepare` is never run
    /// or released, since its objects may not be released on this thread.
    pub fn open_answering(
        key: u64,
        prepare: impl FnOnce(&Mta, &MayBlock) -> windows::core::Result<Vec<Keyed>> + Send + 'static,
        reply: Reply,
    ) {
        let command = Command::Open {
            key,
            prepare: Box::new(prepare),
            reply,
        };
        if let Err((error, command)) = send_to_registrar(command) {
            // A reader's shell starts the thread before its root asks
            // anything, so a reader comes here only once the thread has
            // ended; the objects are leaked rather than released here.
            tracing::warn!(key, %error,
                "a keyed UIA registration was not sent; its objects are kept unreleased");
            if let Command::Open { prepare, reply, .. } = *command {
                std::mem::forget(prepare);
                reply.answer(Err(error));
            }
        }
    }

    /// Ends the caller's registration `key`, as [`close`](Self::close)
    /// ends a registration, and returns once that is done (on the
    /// registering thread itself, without waiting, as `close` does). A key
    /// not open, or the registering thread not running, is nothing to do.
    pub fn close_key(key: u64) {
        Self::close_keyed(Some(key), true);
    }

    /// Ends the caller's registration `key` as
    /// [`close_key`](Self::close_key) does, without waiting: the
    /// registering thread ends it after everything asked of it before.
    pub fn close_key_queued(key: u64) {
        Self::close_keyed(Some(key), false);
    }

    /// Ends every registration opened by key ([`open`](Self::open)), as a
    /// reader's clean end does once its workers have ended, and returns once
    /// each removal is made: every callback in progress has returned.
    pub fn close_every_key() {
        Self::close_keyed(None, true);
    }

    fn close_keyed(key: Option<u64>, waits: bool) {
        let commands = match &*REGISTRAR.lock() {
            Slot::Started(running) if !running.join.is_finished() => running.commands.clone(),
            Slot::Idle | Slot::Started(_) | Slot::Ending => return,
        };
        let (done_tx, done_rx) = mpsc::channel();
        let done = waits.then_some(done_tx);
        let sent = commands.send(Command::CloseKeyed { key, done });
        drop(commands);
        if waits && sent.is_ok() && !REGISTERING.with(std::cell::Cell::get) {
            // A disconnection means the thread ended, removing everything.
            let _ = done_rx.recv();
        }
    }

    /// Has the registering thread run `release`, which releases objects,
    /// after everything asked of it before, without waiting: for objects of
    /// the apartment that a thread which must stay responsive holds, since
    /// a release can call into a slow application, and the registering
    /// thread may block. When the thread does not run and cannot be
    /// started, they are kept unreleased.
    pub fn release_queued(release: Release) {
        if let Err((error, command)) = send_to_registrar(Command::Release(release)) {
            tracing::warn!(%error,
                "objects to release were not sent to the UIA registering thread; they are kept");
            std::mem::forget(command);
        }
    }
}

/// One registration of a keyed open ([`Registration::open_answering`]):
/// its parts, over its scope, its elements given its group.
pub struct Keyed {
    /// What it listens for.
    pub parts: Vec<Part>,
    /// Where.
    pub scope: Scope,
    /// The group its elements are given.
    pub group: Group,
}

/// The answer to a keyed open made without waiting
/// ([`Registration::open_answering`]): given once, with the registration's
/// result, or, dropped unanswered, as when the registering thread ends
/// before it, with the error that the thread ended, so a registration has
/// one answer path.
pub struct Reply {
    answer: Option<Box<dyn FnOnce(windows::core::Result<()>) + Send>>,
}

impl Reply {
    /// A reply that gives its answer to `answer`, on whichever thread
    /// answers: it must not block.
    pub fn new(answer: impl FnOnce(windows::core::Result<()>) + Send + 'static) -> Self {
        Self {
            answer: Some(Box::new(answer)),
        }
    }

    /// Answers it.
    fn answer(mut self, result: windows::core::Result<()>) {
        if let Some(answer) = self.answer.take() {
            answer(result);
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        if let Some(answer) = self.answer.take() {
            answer(Err(ended()));
        }
    }
}

/// What the registering thread is asked to do, each for one registration
/// but [`Command::End`].
enum Command {
    /// Set registration `id` up and make its first registration, replying
    /// once it is made.
    Start {
        id: u64,
        parts: Vec<Part>,
        target: Target,
        failed_reads: Arc<AtomicU32>,
        ready: mpsc::Sender<windows::core::Result<()>>,
    },
    /// Move registration `id` to this target.
    Retarget { id: u64, target: Target },
    /// Reply once every move asked for before has been made.
    Settle { id: u64, done: mpsc::Sender<()> },
    /// Remove what registration `id` registered, and reply.
    Close { id: u64, done: mpsc::Sender<()> },
    /// Set up, under the caller's registration `key`, each registration
    /// `prepare` gives, on this thread, until one fails, and reply.
    Open {
        key: u64,
        prepare: Prepare,
        reply: Reply,
    },
    /// Remove what the caller's registration `key` registered, or every
    /// keyed one's for `None`, and reply, if asked to.
    CloseKeyed {
        key: Option<u64>,
        done: Option<mpsc::Sender<()>>,
    },
    /// Release these objects on this thread.
    Release(Release),
    /// End the thread ([`end_registering_thread`]).
    End,
}

impl Command {
    /// The registration the command is for.
    fn registration(&self) -> Option<u64> {
        match self {
            Self::Start { id, .. }
            | Self::Retarget { id, .. }
            | Self::Settle { id, .. }
            | Self::Close { id, .. } => Some(*id),
            Self::Open { .. } | Self::CloseKeyed { .. } | Self::Release(_) | Self::End => None,
        }
    }
}

/// The later move of registration `id` that lets a move of it be skipped,
/// if `queued`, the commands behind it, holds one before anything else of
/// that registration's that waits for its moves (a settle or a close):
/// only the newest target matters.
fn superseded<'a>(queued: impl IntoIterator<Item = &'a Command>, id: u64) -> Option<&'a Target> {
    for command in queued {
        if command.registration() == Some(id) {
            return match command {
                Command::Retarget { target, .. } => Some(target),
                Command::Start { .. }
                | Command::Settle { .. }
                | Command::Close { .. }
                | Command::Open { .. }
                | Command::CloseKeyed { .. }
                | Command::Release(_)
                | Command::End => None,
            };
        }
    }
    None
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.close();
    }
}

/// Runs `callback`, adding the failed cached reads it makes to
/// `failed_reads`, by the difference between two looks at the thread's
/// count: UIA's callback threads run nothing else of this crate's that
/// takes it.
fn counted(failed_reads: &AtomicU32, callback: impl FnOnce()) {
    let before = crate::calls::peek_failed_reads();
    callback();
    let failed = crate::calls::peek_failed_reads().wrapping_sub(before);
    if failed != 0 {
        failed_reads.fetch_add(failed, Ordering::Relaxed);
    }
}

/// The handler object for a subscription.
enum Handler {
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
    fn of(subscription: Subscription, registration: u64, failed_reads: &Arc<AtomicU32>) -> Self {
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
    fn add_to(
        &self,
        group: &IUIAutomationEventHandlerGroup,
        tree_scope: TreeScope,
        cache: &IUIAutomationCacheRequest,
    ) -> windows::core::Result<()> {
        match self {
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
        }
    }
}

/// A part's handler as the registering thread holds it: with its cache
/// request, and which groups hold it. Each group is
/// given handlers of its own, made from `subscription`, never this one:
/// UI Automation removes a group from an element by its handlers, so a
/// handler two groups shared would leave the element no handler once a
/// move replaced one of the groups there by the other.
struct Built {
    handler: Handler,
    subscription: Subscription,
    cache: IUIAutomationCacheRequest,
    holders: Holders,
}

/// A group built on the registering thread for one registration, for one
/// [`Group`] and one tree scope, kept for the registration's life.
struct BuiltGroup {
    group: Group,
    tree_scope: TreeScope,
    handlers: IUIAutomationEventHandlerGroup,
}

/// An element the registering thread has added a registration's group to,
/// with the group added there, which a later move removes from it.
struct Registered {
    element: IUIAutomationElement,
    group: Group,
    tree_scope: TreeScope,
    handlers: IUIAutomationEventHandlerGroup,
}

/// The registering thread's client, also as `IUIAutomation6` for the event
/// handler groups: one for the process, which every registration's
/// handlers are added to and removed from.
struct Client {
    uia: Uia,
    client: IUIAutomation6,
}

/// What the registering thread holds for one registration: the handlers
/// with their cache requests, the groups built so far, the elements the
/// groups are registered on, and the focus handlers registered on the
/// client.
struct Follower {
    /// Which registration this is, for the log.
    id: u64,
    built: Vec<Built>,
    /// Where each group's handlers add the failed cached reads their
    /// callbacks make.
    failed_reads: Arc<AtomicU32>,
    /// The desktop's root element, fetched before a focus handler was
    /// registered, for the group to be registered on, as NVDA registers its
    /// global group on the root it fetched first.
    desktop_root: Option<IUIAutomationElement>,
    groups: Vec<BuiltGroup>,
    registered: Vec<Registered>,
    /// The groups a move no longer wanted whose removal failed, still live
    /// on the client: [`Follower::close`] tries them again.
    unremoved: Vec<Registered>,
    /// The focus handlers registered on the client, which
    /// [`Follower::close`] removes.
    focus_handlers: Vec<IUIAutomationFocusChangedEventHandler>,
}

/// The registering thread: creates the process's client, says whether it
/// could, then makes what it is asked, in order, until it is ended
/// ([`end_registering_thread`]). It waits on its commands and wakes for
/// nothing else.
fn serve(
    ready: &mpsc::Sender<windows::core::Result<()>>,
    received: &mpsc::Receiver<Command>,
    may_block: &MayBlock,
) {
    let (client, mta) = match joined() {
        Ok(joined) => joined,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    REGISTERING.with(|registering| registering.set(true));
    let mut followers: Vec<Follower> = Vec::new();
    // Closed registrations with a group or focus handler whose removal
    // failed, still live on the client until `RemoveAllEventHandlers`.
    let mut unremoved: Vec<Follower> = Vec::new();
    let mut queue: VecDeque<Command> = VecDeque::new();
    // The registrations opened by the caller's key, with their ids.
    let mut keys: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    'serving: while let Ok(command) = received.recv() {
        queue.push_back(command);
        loop {
            queue.extend(received.try_iter());
            let Some(command) = queue.pop_front() else {
                break;
            };
            match command {
                Command::Start {
                    id,
                    parts,
                    target,
                    failed_reads,
                    ready,
                } => {
                    let held = (&mut followers, &mut unremoved);
                    let started = start(&client, (id, parts, &target), &failed_reads, held);
                    let _ = ready.send(started);
                }
                Command::Retarget { id, target } => {
                    // Only the newest target matters: one queued behind
                    // it, before a settle or a close that waits for it,
                    // is made instead.
                    if let Some(later) = superseded(&queue, id) {
                        tracing::debug!(
                            registration = id,
                            to = describe(&target.scope),
                            later = describe(&later.scope),
                            later_group = ?later.group,
                            "a UIA subscription's move is skipped: a later move replaces it"
                        );
                        continue;
                    }
                    if let Some(follower) = followers.iter_mut().find(|follower| follower.id == id)
                    {
                        // No one waits on a move: what it failed is logged
                        // where it failed, and the follow's own events end
                        // it as NVDA's do.
                        if let Err(error) = follower.move_to(&client, &target) {
                            tracing::warn!(registration = id, %error,
                                "a UIA subscription's move registered on no element");
                        }
                    }
                }
                Command::Settle { done, .. } => {
                    let _ = done.send(());
                }
                Command::Close { id, done } => {
                    close(&client, id, &mut followers, &mut unremoved);
                    let _ = done.send(());
                }
                Command::Open {
                    key,
                    prepare,
                    reply,
                } => {
                    let held = (&mut followers, &mut unremoved);
                    reply.answer(open_prepared(
                        &client,
                        &mut keys,
                        (key, prepare, &mta, may_block),
                        held,
                    ));
                }
                Command::Release(release) => release(may_block),
                Command::CloseKeyed { key, done } => {
                    let ids: Vec<u64> = match key {
                        Some(key) => keys.remove(&key).unwrap_or_default(),
                        None => std::mem::take(&mut keys).into_values().flatten().collect(),
                    };
                    for id in ids {
                        close(&client, id, &mut followers, &mut unremoved);
                    }
                    note_kept(unremoved.len());
                    if let Some(done) = done {
                        let _ = done.send(());
                    }
                }
                Command::End => break 'serving,
            }
        }
    }
    // SAFETY: removing the registering client's own registrations, before
    // teardown.
    let removed = record_registration("uia remove all event handlers", None, None, || unsafe {
        client.uia.client().RemoveAllEventHandlers()
    });
    tracing::debug!(
        result = ?removed,
        open = followers.len(),
        closed_with_live_handlers = unremoved.len(),
        "the UIA registering thread ends: RemoveAllEventHandlers"
    );
    // The commands not made, the handlers, the cache requests, the groups,
    // the elements, and the client are released before the thread leaves
    // the apartment `Uia::new` joined it to.
    drop(queue);
    drop(followers);
    drop(unremoved);
    note_kept(0);
    drop(client);
    mta.leave();
    crate::com::leave_mta();
}

/// Whether registration `registration`'s call into an application, which
/// took `elapsed`, ended by UIA's connection timeout: such a call reports
/// success (`books/dev/src/reference/uia-bugs.md`, "A registration that times out reports
/// success"), so its time past the timeout is the only sign. Each one is
/// an observation point for a test that counts them.
fn timed_out(registration: u64, elapsed: Duration) -> bool {
    let timed_out = elapsed > crate::UIA_CONNECTION_TIMEOUT;
    #[cfg(any(test, feature = "faults"))]
    if timed_out {
        verbatim_faults::reach(
            verbatim_faults::Fault::RegistrationCallPassedTimeout,
            &registration,
        );
    }
    #[cfg(not(any(test, feature = "faults")))]
    let _ = registration;
    timed_out
}

/// Logs one registration call into an application, `call` on `element`,
/// with its result and how long it took: at debug level, or at warn level
/// when it took longer than UIA's connection timeout, or when it is a
/// removal (`removal`) that failed, whatever its time, since the group it
/// leaves live goes on delivering. The element is named by its runtime id,
/// which is local; its window would take a cached read the caller's
/// element is not known to hold, or a call into the application that has
/// just failed to answer.
fn log_call(
    (call, removal): (&str, bool),
    registration: u64,
    element: &IUIAutomationElement,
    result: &windows::core::Result<()>,
    elapsed: Duration,
) {
    // The runtime id is read only for a line that is written.
    let elapsed_ms = elapsed.as_millis();
    if timed_out(registration, elapsed) {
        let runtime_id = crate::com::runtime_id(element);
        tracing::warn!(
            registration,
            ?runtime_id,
            ?result,
            elapsed_ms,
            "{call} took longer than UIA's connection timeout"
        );
    } else if removal && result.is_err() {
        let runtime_id = crate::com::runtime_id(element);
        tracing::warn!(
            registration,
            ?runtime_id,
            ?result,
            elapsed_ms,
            "{call} failed; the group stays live"
        );
    } else if tracing::enabled!(tracing::Level::DEBUG) {
        let runtime_id = crate::com::runtime_id(element);
        tracing::debug!(registration, ?runtime_id, ?result, elapsed_ms, "{call}");
    }
}

/// A cache request the parts asking for its properties and patterns share.
type SharedCache = (
    Arc<[UIA_PROPERTY_ID]>,
    &'static [UIA_PATTERN_ID],
    IUIAutomationCacheRequest,
);

/// Sets registration `id` up and makes its first registration
/// ([`Follower::set_up`]), keeping it in `followers`, or what of it is
/// still live after a failure in `unremoved`.
fn start(
    client: &Client,
    (id, parts, target): (u64, Vec<Part>, &Target),
    failed_reads: &Arc<AtomicU32>,
    (followers, unremoved): (&mut Vec<Follower>, &mut Vec<Follower>),
) -> windows::core::Result<()> {
    match Follower::set_up(client, id, parts, target, failed_reads) {
        Ok(mut follower) => match follower.move_to(client, target) {
            Ok(()) => {
                followers.push(follower);
                Ok(())
            }
            // Nothing wanted holds the group, so the registration is not
            // made: its focus handlers are removed as a closed one's are.
            Err(error) => {
                unremoved.extend(follower.close(client));
                note_kept(unremoved.len());
                Err(error)
            }
        },
        Err((error, live)) => {
            unremoved.extend(live.map(|live| *live));
            note_kept(unremoved.len());
            Err(error)
        }
    }
}

/// The registering thread's client, and its proof of the apartment the
/// client joined it to, which a keyed open's objects are of.
fn joined() -> windows::core::Result<(Client, Mta)> {
    let uia = Uia::new()?;
    let client = uia.client().cast()?;
    let client = Client { uia, client };
    match Mta::join() {
        Ok(mta) => Ok((client, mta)),
        Err(error) => {
            drop(client);
            crate::com::leave_mta();
            Err(error)
        }
    }
}

/// What a keyed open registers, made on the registering thread.
type Prepare = Box<dyn FnOnce(&Mta, &MayBlock) -> windows::core::Result<Vec<Keyed>> + Send>;

/// What releases objects on the registering thread, which may block.
pub type Release = Box<dyn FnOnce(&MayBlock) + Send>;

/// Opens each registration `prepare` gives, run here, under the caller's
/// `key`, until one fails.
fn open_prepared(
    client: &Client,
    keys: &mut BTreeMap<u64, Vec<u64>>,
    (key, prepare, mta, may_block): (u64, Prepare, &Mta, &MayBlock),
    (followers, unremoved): (&mut Vec<Follower>, &mut Vec<Follower>),
) -> windows::core::Result<()> {
    let started = Instant::now();
    let opened = prepare(mta, may_block).and_then(|keyed| {
        keyed.into_iter().try_for_each(|keyed| {
            let held = (&mut *followers, &mut *unremoved);
            open(client, keys, key, keyed, held)
        })
    });
    let elapsed_ms = started.elapsed().as_millis();
    tracing::debug!(key, result = ?opened, elapsed_ms, "a keyed UIA registration");
    opened
}

/// Opens a registration of `keyed` ([`start`]) under the caller's `key`,
/// keeping its id among the key's in `keys`.
fn open(
    client: &Client,
    keys: &mut BTreeMap<u64, Vec<u64>>,
    key: u64,
    keyed: Keyed,
    held: (&mut Vec<Follower>, &mut Vec<Follower>),
) -> windows::core::Result<()> {
    let Keyed {
        parts,
        scope,
        group,
    } = keyed;
    let target = Target {
        scope,
        group,
        also: Vec::new(),
    };
    tracing::debug!(
        key,
        to = describe(&target.scope),
        "a keyed UIA registration opens"
    );
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let failed_reads = Arc::new(AtomicU32::new(0));
    start(client, (id, parts, &target), &failed_reads, held)?;
    keys.entry(key).or_default().push(id);
    Ok(())
}

/// Closes registration `id`, if `followers` holds it, keeping what of it
/// is still live after a failed removal in `unremoved`.
fn close(client: &Client, id: u64, followers: &mut Vec<Follower>, unremoved: &mut Vec<Follower>) {
    if let Some(at) = followers.iter().position(|follower| follower.id == id)
        && let Some(live) = followers.swap_remove(at).close(client)
    {
        unremoved.push(live);
    }
    note_kept(unremoved.len());
}

impl Follower {
    /// Sets registration `id` up on the registering thread: each part's
    /// handler with its cache request, and any focus handler registered on
    /// the client in NVDA's order (the desktop's root fetched first, for a
    /// desktop registration), before any group is. On an error, what it
    /// had registered is removed, and the registration is answered with
    /// the error when a removal failed, holding only what is still live,
    /// for the registering thread to keep until it ends.
    fn set_up(
        client: &Client,
        id: u64,
        parts: Vec<Part>,
        target: &Target,
        failed_reads: &Arc<AtomicU32>,
    ) -> Result<Self, (windows::core::Error, Option<Box<Self>>)> {
        let uia = &client.uia;
        // Parts asking for the same properties share one cache request, as
        // every one of NVDA's global handlers carries its one base cache
        // request.
        let mut caches: Vec<SharedCache> = Vec::new();
        let built = parts
            .into_iter()
            .map(|part| {
                let shared = caches.iter().find(|(properties, patterns, _)| {
                    *properties == part.properties && *patterns == part.patterns
                });
                let cache = if let Some((_, _, cache)) = shared {
                    cache.clone()
                } else {
                    let cache = crate::cache::cache_request(uia.client(), &part.properties)?;
                    for &pattern in part.patterns {
                        // SAFETY: `cache` is a live cache request; a pattern id
                        // is a plain value.
                        unsafe { cache.AddPattern(pattern) }?;
                    }
                    caches.push((Arc::clone(&part.properties), part.patterns, cache.clone()));
                    cache
                };
                Ok(Built {
                    cache,
                    handler: Handler::of(part.subscription.clone(), id, failed_reads),
                    subscription: part.subscription,
                    holders: part.holders,
                })
            })
            .collect::<windows::core::Result<Vec<_>>>()
            .map_err(|error| (error, None))?;
        // NVDA's order (`UIAHandler/__init__.py` 547 to 593): the desktop's
        // root element is fetched first, then the focus handler goes on the
        // client, and only then is the group registered, on that root. A
        // focus handler registered after the group receives the second
        // identity Windows Terminal raises focus from (NVDA itself does,
        // its handler registered again after its group: 55 times in 40
        // openings; `books/dev/src/reference/crates/verbatim-uia.md`, "Event registrations").
        let has_focus = built
            .iter()
            .any(|built| matches!(built.handler, Handler::Focus(_)));
        let desktop_root = match (&target.scope, built.first()) {
            (Scope::Desktop, Some(first)) if has_focus => {
                // SAFETY: the cache request is live and owned by this
                // thread's client.
                Some(
                    unsafe { uia.client().GetRootElementBuildCache(&first.cache) }
                        .map_err(|error| (error, None))?,
                )
            }
            _ => None,
        };
        let mut follower = Self {
            id,
            built,
            failed_reads: Arc::clone(failed_reads),
            desktop_root,
            groups: Vec::new(),
            registered: Vec::new(),
            unremoved: Vec::new(),
            focus_handlers: Vec::new(),
        };
        let focus: Vec<_> = follower
            .built
            .iter()
            .filter_map(|built| match &built.handler {
                Handler::Focus(handler) => Some((handler.clone(), built.cache.clone())),
                Handler::Properties(..)
                | Handler::Structure(_)
                | Handler::Event(..)
                | Handler::Events(..)
                | Handler::Notifications(_)
                | Handler::ActiveTextPosition(_) => None,
            })
            .collect();
        for (index, (handler, cache)) in focus.into_iter().enumerate() {
            let started = Instant::now();
            #[cfg(any(test, feature = "faults"))]
            let refused =
                verbatim_faults::hit(verbatim_faults::Fault::AddFocusHandler, &(id, index));
            #[cfg(not(any(test, feature = "faults")))]
            let refused = {
                let _ = index;
                false
            };
            let added = if refused {
                Err(failed_call())
            } else {
                // SAFETY: the cache and handler are live and owned by this
                // thread's client, which keeps its own references to both.
                record_registration(
                    "uia add focus changed event handler",
                    Some(id),
                    None,
                    || unsafe { uia.client().AddFocusChangedEventHandler(&cache, &handler) },
                )
            };
            let elapsed_ms = started.elapsed().as_millis();
            if timed_out(id, started.elapsed()) {
                tracing::warn!(
                    registration = id,
                    result = ?added,
                    elapsed_ms,
                    "AddFocusChangedEventHandler took longer than UIA's connection timeout"
                );
            } else {
                tracing::debug!(
                    registration = id,
                    result = ?added,
                    elapsed_ms,
                    "AddFocusChangedEventHandler"
                );
            }
            if let Err(error) = added {
                // What this registration added before is removed; it has
                // no groups yet. A focus handler whose removal failed is
                // kept, as a closed registration's is.
                return Err((error, follower.close(client).map(Box::new)));
            }
            follower.focus_handlers.push(handler);
        }
        Ok(follower)
    }

    /// Moves the registration to `target`: adds the target's group to each
    /// of its elements that does not already have it, then removes from
    /// every element that is no longer in the target the group added there
    /// (module doc).
    ///
    /// # Errors
    ///
    /// The first failure, to resolve an element or to add the group to
    /// one, when something was wanted and no wanted element holds the
    /// group after the move. A move that holds some of what it wanted
    /// answers `Ok`, each failure logged, as NVDA logs and goes on.
    fn move_to(&mut self, client: &Client, target: &Target) -> windows::core::Result<()> {
        let mut failures = Vec::new();
        let (elements, tree_scope) = self.resolve(client, &target.scope, &mut failures);
        let also: Vec<_> = target
            .also
            .iter()
            .filter_map(|(agile, group)| match agile.resolve() {
                Ok(element) => Some((element, *group, TreeScope_Element)),
                Err(error) => {
                    failures.push(error);
                    None
                }
            })
            .collect();
        let wanted: Vec<(IUIAutomationElement, Group, TreeScope)> = elements
            .into_iter()
            .map(|element| (element, target.group, tree_scope))
            .chain(also)
            .collect();
        tracing::debug!(
            registration = self.id,
            from = ?self
                .registered
                .iter()
                .map(|registered| (crate::com::runtime_id_or_none(&registered.element), registered.group))
                .collect::<Vec<_>>(),
            to = describe(&target.scope),
            elements = ?wanted
                .iter()
                .map(|(element, group, _)| (crate::com::runtime_id_or_none(element), *group))
                .collect::<Vec<_>>(),
            group = ?target.group,
            "a UIA subscription moves"
        );
        let mut built = Vec::new();
        for (element, group, tree_scope) in wanted {
            match self.group(client, group, tree_scope) {
                Ok(handlers) => built.push((element, group, tree_scope, handlers)),
                Err(error) => {
                    tracing::warn!(%error, "a UIA event handler group could not be built");
                    failures.push(error);
                }
            }
        }
        let previous = std::mem::take(&mut self.registered);
        let (each, previous) = plan_move(previous, built, |registered, wanted| {
            let (element, group, tree_scope, _) = wanted;
            registered.group == *group
                && registered.tree_scope == *tree_scope
                && same(client, &registered.element, element)
        });
        let mut now = Vec::new();
        for ((element, group, tree_scope, handlers), kept) in each {
            if let Some(kept) = kept {
                tracing::debug!(
                    runtime_id = ?crate::com::runtime_id(&element),
                    "the element already has the group; no call is made"
                );
                now.push(kept);
                continue;
            }
            let started = Instant::now();
            // SAFETY: the element and group are live and owned by this
            // thread's client.
            let added = record_registration(
                "uia add event handler group",
                Some(self.id),
                Some(&element),
                || unsafe { client.client.AddEventHandlerGroup(&element, &handlers) },
            );
            log_call(
                ("AddEventHandlerGroup", false),
                self.id,
                &element,
                &added,
                started.elapsed(),
            );
            // On an error, as NVDA logs it and goes on: the element has
            // most likely gone, and nothing is registered on it.
            match added {
                Ok(()) => now.push(Registered {
                    element,
                    group,
                    tree_scope,
                    handlers,
                }),
                Err(error) => failures.push(error),
            }
        }
        let unremoved = self.remove(client, previous);
        self.unremoved.extend(unremoved);
        self.registered = now;
        match (self.registered.is_empty(), failures.into_iter().next()) {
            (true, Some(first)) => Err(first),
            (false, Some(_) | None) | (true, None) => Ok(()),
        }
    }

    /// Removes from each of `registered` the group added there, once each,
    /// and answers those whose removal failed, which stay live on the
    /// client (a removal made in the gap after a registration that timed
    /// out fails and leaves the group live; `books/dev/src/reference/uia-bugs.md`, "A
    /// registration that times out reports success").
    fn remove(&self, client: &Client, registered: Vec<Registered>) -> Vec<Registered> {
        let mut failed = Vec::new();
        for registered in registered {
            let started = Instant::now();
            #[cfg(any(test, feature = "faults"))]
            // The runtime id is a call into the application, made only
            // while the point is armed.
            let refused = verbatim_faults::hit_with(verbatim_faults::Fault::RemoveGroup, || {
                (self.id, crate::com::runtime_id_or_none(&registered.element))
            });
            #[cfg(not(any(test, feature = "faults")))]
            let refused = false;
            let removed = if refused {
                Err(failed_call())
            } else {
                // SAFETY: the element and the group added there are live
                // and owned by this thread's client.
                record_registration(
                    "uia remove event handler group",
                    Some(self.id),
                    Some(&registered.element),
                    || unsafe {
                        client
                            .client
                            .RemoveEventHandlerGroup(&registered.element, &registered.handlers)
                    },
                )
            };
            log_call(
                ("RemoveEventHandlerGroup", true),
                self.id,
                &registered.element,
                &removed,
                started.elapsed(),
            );
            if removed.is_err() {
                failed.push(registered);
            }
        }
        failed
    }

    /// Ends the registration: removes every group it registered, those a
    /// move failed to remove included, and its focus handlers, each removal
    /// tried once and waiting for that handler's callbacks in progress,
    /// then releases its objects. Answers the registration again, holding
    /// only what is still live, when a removal failed, so that the
    /// registering thread keeps it until it ends.
    fn close(mut self, client: &Client) -> Option<Self> {
        let mut registered = std::mem::take(&mut self.registered);
        registered.append(&mut self.unremoved);
        self.unremoved = self.remove(client, registered);
        for (index, handler) in std::mem::take(&mut self.focus_handlers)
            .into_iter()
            .enumerate()
        {
            let started = Instant::now();
            #[cfg(any(test, feature = "faults"))]
            let refused = verbatim_faults::hit(
                verbatim_faults::Fault::RemoveFocusHandler,
                &(self.id, index),
            );
            #[cfg(not(any(test, feature = "faults")))]
            let refused = {
                let _ = index;
                false
            };
            let removed = if refused {
                Err(failed_call())
            } else {
                // SAFETY: the handler is live and was registered on this
                // client.
                record_registration(
                    "uia remove focus changed event handler",
                    Some(self.id),
                    None,
                    || unsafe { client.uia.client().RemoveFocusChangedEventHandler(&handler) },
                )
            };
            let elapsed = started.elapsed();
            let elapsed_ms = elapsed.as_millis();
            if timed_out(self.id, elapsed) {
                tracing::warn!(
                    registration = self.id,
                    result = ?removed,
                    elapsed_ms,
                    "RemoveFocusChangedEventHandler took longer than UIA's connection timeout"
                );
            } else if removed.is_err() {
                tracing::warn!(
                    registration = self.id,
                    result = ?removed,
                    elapsed_ms,
                    "RemoveFocusChangedEventHandler failed; the handler stays live"
                );
            } else {
                tracing::debug!(
                    registration = self.id,
                    result = ?removed,
                    elapsed_ms,
                    "RemoveFocusChangedEventHandler"
                );
            }
            if removed.is_err() {
                self.focus_handlers.push(handler);
            }
        }
        if self.unremoved.is_empty() && self.focus_handlers.is_empty() {
            return None;
        }
        tracing::warn!(
            registration = self.id,
            groups = self.unremoved.len(),
            focus_handlers = self.focus_handlers.len(),
            "a closed UIA subscription keeps handlers whose removal failed until the registering thread ends"
        );
        Some(self)
    }

    /// The elements of `scope`, and the tree scope a group registered on
    /// them listens over. The elements of a scope of elements or of their
    /// subtrees are the caller's, resolved here, a local call. The
    /// desktop's root is fetched with the first part's cache request, and
    /// UIA serves it in this process.
    fn resolve(
        &self,
        client: &Client,
        scope: &Scope,
        failures: &mut Vec<windows::core::Error>,
    ) -> (Vec<IUIAutomationElement>, TreeScope) {
        let mut resolved = |agile: &AgileReference<IUIAutomationElement>| match agile.resolve() {
            Ok(element) => Some(element),
            Err(error) => {
                failures.push(error);
                None
            }
        };
        let Some(cache) = self.built.first().map(|built| &built.cache) else {
            return (Vec::new(), TreeScope_Element);
        };
        match scope {
            Scope::Nothing => (Vec::new(), TreeScope_Element),
            Scope::Subtrees(elements) => (
                elements.iter().filter_map(&mut resolved).collect(),
                TreeScope_Subtree,
            ),
            Scope::Desktop => (
                match &self.desktop_root {
                    Some(root) => vec![root.clone()],
                    // SAFETY: `cache` is a live cache request owned by this
                    // thread.
                    None => match unsafe { client.uia.client().GetRootElementBuildCache(cache) } {
                        Ok(root) => vec![root],
                        Err(error) => {
                            failures.push(error);
                            Vec::new()
                        }
                    },
                },
                TreeScope_Subtree,
            ),
            Scope::Elements(elements) => (
                elements.iter().filter_map(&mut resolved).collect(),
                TreeScope_Element,
            ),
        }
    }

    /// The event handler group for `group` over `tree_scope`, built on its
    /// first use and kept: each part the group holds, with the part's own
    /// cache request and a handler made for this group alone ([`Built`]).
    /// Local: nothing is registered until the group is.
    fn group(
        &mut self,
        client: &Client,
        group: Group,
        tree_scope: TreeScope,
    ) -> windows::core::Result<IUIAutomationEventHandlerGroup> {
        if let Some(built) = self
            .groups
            .iter()
            .find(|built| built.group == group && built.tree_scope == tree_scope)
        {
            return Ok(built.handlers.clone());
        }
        // SAFETY: a local call on this thread's live client.
        let handlers = unsafe { client.client.CreateEventHandlerGroup() }?;
        for built in &self.built {
            if group.holds(built.holders) {
                Handler::of(built.subscription.clone(), self.id, &self.failed_reads).add_to(
                    &handlers,
                    tree_scope,
                    &built.cache,
                )?;
            }
        }
        self.groups.push(BuiltGroup {
            group,
            tree_scope,
            handlers: handlers.clone(),
        });
        Ok(handlers)
    }
}

/// Whether `a` and `b` are the same element, by UIA's own comparison,
/// which compares their runtime ids, kept with each element
/// (`books/dev/src/reference/performance.md`, "What counts as a call"). NVDA tests whether
/// an element has its group by membership of a set of the element
/// pointers it added the group to, not by `CompareElements`, so it
/// removes and adds the group again for a new pointer to the same
/// element, where Verbatim keeps it; what is registered is the same.
fn same(client: &Client, a: &IUIAutomationElement, b: &IUIAutomationElement) -> bool {
    // SAFETY: both elements are live, owned by this thread.
    unsafe { client.uia.client().CompareElements(a, b) }.is_ok_and(windows_core::BOOL::as_bool)
}

/// A move's plan (module doc): each of `wanted`, in order, with the first
/// of `previous` not kept for an element before it that `same` says is that
/// element with the group wanted, which the move keeps, making no call for
/// the element, or with none, so that the group is added there; and the
/// rest of `previous`, whose groups the move removes.
fn plan_move<P, E>(
    mut previous: Vec<P>,
    wanted: Vec<E>,
    same: impl Fn(&P, &E) -> bool,
) -> (Vec<(E, Option<P>)>, Vec<P>) {
    let each: Vec<(E, Option<P>)> = wanted
        .into_iter()
        .map(|element| {
            let at = previous
                .iter()
                .position(|registered| same(registered, &element));
            (element, at.map(|at| previous.swap_remove(at)))
        })
        .collect();
    (each, previous)
}

/// A scope, for the debug log of a move.
fn describe(scope: &Scope) -> String {
    match scope {
        Scope::Nothing => "nothing".to_owned(),
        Scope::Subtrees(elements) => format!("the subtrees of {} elements", elements.len()),
        Scope::Desktop => "the desktop".to_owned(),
        Scope::Elements(elements) => format!("{} elements", elements.len()),
    }
}

/// The `#[implement]`-generated COM objects live in their own module so the
/// module-level allow covers the macro's generated glue without loosening the
/// lint elsewhere.
mod handlers {
    #![allow(clippy::inline_always, clippy::ref_as_ptr)]

    use windows::Win32::System::Com::SAFEARRAY;
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{
        IUIAutomationActiveTextPositionChangedEventHandler_Impl, IUIAutomationElement,
        IUIAutomationEventHandler_Impl, IUIAutomationNotificationEventHandler_Impl,
        IUIAutomationPropertyChangedEventHandler_Impl,
        IUIAutomationStructureChangedEventHandler_Impl, IUIAutomationTextRange, NotificationKind,
        NotificationProcessing, StructureChangeType, UIA_EVENT_ID, UIA_PROPERTY_ID,
    };
    use windows_core::implement;

    use super::{
        ActiveTextPositionCallback, EventCallback, NotificationCallback, PropertyCallback,
        PropertyValueCallback, StructureCallback,
    };

    /// The active text position handler.
    #[implement(
        windows::Win32::UI::Accessibility::IUIAutomationActiveTextPositionChangedEventHandler
    )]
    pub struct ActiveTextPositionHandler {
        pub callback: ActiveTextPositionCallback,
        /// The registration it was made for, which its `callback` line names.
        pub registration: u64,
    }

    impl IUIAutomationActiveTextPositionChangedEventHandler_Impl for ActiveTextPositionHandler_Impl {
        fn HandleActiveTextPositionChangedEvent(
            &self,
            sender: windows_core::Ref<IUIAutomationElement>,
            range: windows_core::Ref<IUIAutomationTextRange>,
        ) -> windows_core::Result<()> {
            if let Some(element) = sender.as_ref() {
                crate::com::log_arrival(
                    &crate::com::Arrival {
                        event: "active text position",
                        registration: self.registration,
                        id: 0,
                        value: None,
                    },
                    element,
                );
                crate::com::guarded("active text position", || {
                    (self.callback)(element, range.as_ref());
                });
            } else {
                crate::com::log_no_sender(&crate::com::Arrival {
                    event: "active text position",
                    registration: self.registration,
                    id: 0,
                    value: None,
                });
            }
            Ok(())
        }
    }

    /// The property-change handler.
    #[implement(windows::Win32::UI::Accessibility::IUIAutomationPropertyChangedEventHandler)]
    pub struct PropertyHandler {
        pub callback: PropertyCallback,
        /// The registration it was made for, which its `callback` line names.
        pub registration: u64,
    }

    impl IUIAutomationPropertyChangedEventHandler_Impl for PropertyHandler_Impl {
        fn HandlePropertyChangedEvent(
            &self,
            sender: windows_core::Ref<IUIAutomationElement>,
            propertyid: UIA_PROPERTY_ID,
            newvalue: &VARIANT,
        ) -> windows_core::Result<()> {
            if let Some(element) = sender.as_ref() {
                crate::com::log_arrival(
                    &crate::com::Arrival {
                        event: "property",
                        registration: self.registration,
                        id: propertyid.0,
                        value: Some(newvalue),
                    },
                    element,
                );
                crate::com::guarded("property", || (self.callback)(element, propertyid.0));
            } else {
                crate::com::log_no_sender(&crate::com::Arrival {
                    event: "property",
                    registration: self.registration,
                    id: propertyid.0,
                    value: Some(newvalue),
                });
            }
            Ok(())
        }
    }

    /// The property-change handler that passes on the new value.
    #[implement(windows::Win32::UI::Accessibility::IUIAutomationPropertyChangedEventHandler)]
    pub struct PropertyValueHandler {
        pub callback: PropertyValueCallback,
        /// The registration it was made for, which its `callback` line names.
        pub registration: u64,
    }

    impl IUIAutomationPropertyChangedEventHandler_Impl for PropertyValueHandler_Impl {
        fn HandlePropertyChangedEvent(
            &self,
            sender: windows_core::Ref<IUIAutomationElement>,
            propertyid: UIA_PROPERTY_ID,
            newvalue: &VARIANT,
        ) -> windows_core::Result<()> {
            if let Some(element) = sender.as_ref() {
                crate::com::log_arrival(
                    &crate::com::Arrival {
                        event: "property",
                        registration: self.registration,
                        id: propertyid.0,
                        value: Some(newvalue),
                    },
                    element,
                );
                crate::com::guarded("property", || {
                    (self.callback)(element, propertyid.0, newvalue);
                });
            } else {
                crate::com::log_no_sender(&crate::com::Arrival {
                    event: "property",
                    registration: self.registration,
                    id: propertyid.0,
                    value: Some(newvalue),
                });
            }
            Ok(())
        }
    }

    /// The structure-change handler.
    #[implement(windows::Win32::UI::Accessibility::IUIAutomationStructureChangedEventHandler)]
    pub struct StructureHandler {
        pub callback: StructureCallback,
        /// The registration it was made for, which its `callback` line names.
        pub registration: u64,
    }

    impl IUIAutomationStructureChangedEventHandler_Impl for StructureHandler_Impl {
        fn HandleStructureChangedEvent(
            &self,
            sender: windows_core::Ref<IUIAutomationElement>,
            changetype: StructureChangeType,
            _runtimeid: *const SAFEARRAY,
        ) -> windows_core::Result<()> {
            if let Some(element) = sender.as_ref() {
                crate::com::log_arrival(
                    &crate::com::Arrival {
                        event: "structure",
                        registration: self.registration,
                        id: changetype.0,
                        value: None,
                    },
                    element,
                );
                crate::com::guarded("structure", || (self.callback)(element, changetype));
            } else {
                crate::com::log_no_sender(&crate::com::Arrival {
                    event: "structure",
                    registration: self.registration,
                    id: changetype.0,
                    value: None,
                });
            }
            Ok(())
        }
    }

    /// The automation-event handler.
    #[implement(windows::Win32::UI::Accessibility::IUIAutomationEventHandler)]
    pub struct EventHandler {
        pub callback: EventCallback,
        /// The registration it was made for, which its `callback` line names.
        pub registration: u64,
    }

    impl IUIAutomationEventHandler_Impl for EventHandler_Impl {
        fn HandleAutomationEvent(
            &self,
            sender: windows_core::Ref<IUIAutomationElement>,
            eventid: UIA_EVENT_ID,
        ) -> windows_core::Result<()> {
            if let Some(element) = sender.as_ref() {
                crate::com::log_arrival(
                    &crate::com::Arrival {
                        event: "event",
                        registration: self.registration,
                        id: eventid.0,
                        value: None,
                    },
                    element,
                );
                crate::com::guarded("event", || (self.callback)(element, eventid.0));
            } else {
                crate::com::log_no_sender(&crate::com::Arrival {
                    event: "event",
                    registration: self.registration,
                    id: eventid.0,
                    value: None,
                });
            }
            Ok(())
        }
    }

    /// The notification handler.
    #[implement(windows::Win32::UI::Accessibility::IUIAutomationNotificationEventHandler)]
    pub struct NotificationHandler {
        pub callback: NotificationCallback,
        /// The registration it was made for, which its `callback` line names.
        pub registration: u64,
    }

    impl IUIAutomationNotificationEventHandler_Impl for NotificationHandler_Impl {
        fn HandleNotificationEvent(
            &self,
            sender: windows_core::Ref<IUIAutomationElement>,
            notificationkind: NotificationKind,
            notificationprocessing: NotificationProcessing,
            displaystring: &windows_core::BSTR,
            activityid: &windows_core::BSTR,
        ) -> windows_core::Result<()> {
            if let Some(element) = sender.as_ref() {
                crate::com::log_arrival(
                    &crate::com::Arrival {
                        event: "notification",
                        registration: self.registration,
                        id: notificationkind.0,
                        value: None,
                    },
                    element,
                );
                crate::com::guarded("notification", || {
                    let display = (!displaystring.is_empty()).then(|| displaystring.to_string());
                    let activity = (!activityid.is_empty()).then(|| activityid.to_string());
                    (self.callback)(
                        element,
                        notificationkind,
                        notificationprocessing,
                        display,
                        activity,
                    );
                });
            } else {
                crate::com::log_no_sender(&crate::com::Arrival {
                    event: "notification",
                    registration: self.registration,
                    id: notificationkind.0,
                    value: None,
                });
            }
            Ok(())
        }
    }
}

/// Makes a registration's call `make` on the registration thread, written
/// as a `call` line of `kind` with the registration's id and the element's
/// runtime id, a local read, and an `answer` line with its raw outcome
/// (`docs/design/recording.md`, section 3.2): the replay delivers a
/// recorded event only where the code registered for it.
fn record_registration(
    kind: &str,
    registration: Option<u64>,
    element: Option<&IUIAutomationElement>,
    make: impl FnOnce() -> windows::core::Result<()>,
) -> windows::core::Result<()> {
    use verbatim_recording::raw::Raw;
    verbatim_recording::recorder::get().call(
        kind,
        || {
            let mut args = Vec::new();
            if let Some(registration) = registration {
                args.push(Raw::Uint(registration));
            }
            if let Some(element) = element {
                args.push(match crate::com::runtime_id(element) {
                    Ok(id) => Raw::List(
                        id.into_iter()
                            .map(|part| Raw::Int(i64::from(part)))
                            .collect(),
                    ),
                    Err(error) => Raw::Hresult(error.code().0),
                });
            }
            args
        },
        make,
        |made| match made {
            Ok(()) => Raw::Null,
            Err(error) => Raw::Hresult(error.code().0),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::{Command, Group, Holders, Scope, Target, plan_move, superseded};
    use verbatim_win32::threads::MayBlock;

    /// While the registering thread ends, which waits for any callback in
    /// progress without the slot's lock, a registration asked for is not
    /// sent and starts no second thread. A slot of the test's own, so no
    /// other test's registering thread is touched.
    #[test]
    fn nothing_starts_a_registering_thread_while_one_ends() {
        use super::{Slot, running_registrar};

        let mut slot = Slot::Ending;
        assert!(running_registrar(&mut slot).is_err(), "refused");
        assert!(matches!(slot, Slot::Ending), "no thread started");
    }

    /// Each group holds the parts it should, as (extended only, text
    /// events): the group without text events holds the base parts and the
    /// extended ones but for the text and caret events, base or extended.
    #[test]
    fn the_group_without_text_events_holds_every_part_but_the_text_events() {
        let parts = [(false, false), (false, true), (true, false), (true, true)];
        let held = |group: Group, value_only: bool| -> Vec<bool> {
            parts
                .iter()
                .map(|&(extended_only, text_events)| {
                    group.holds(if value_only {
                        Holders::ValueAlone
                    } else {
                        Holders::Shared {
                            extended_only,
                            text_events,
                        }
                    })
                })
                .collect()
        };
        assert_eq!(held(Group::Base, false), [true, true, false, false]);
        assert_eq!(held(Group::Extended, false), [true, true, true, true]);
        assert_eq!(
            held(Group::ExtendedWithoutTextEvents, false),
            [true, false, true, false]
        );
        assert_eq!(held(Group::Value, false), [false; 4]);
        for group in [
            Group::Base,
            Group::Extended,
            Group::ExtendedWithoutTextEvents,
        ] {
            assert_eq!(held(group, true), [false; 4], "{group:?} and a value part");
        }
        assert_eq!(held(Group::Value, true), [true; 4]);
    }

    /// An element the registering thread has registered on, by name, with
    /// its group, for the plan's tests.
    #[derive(Debug)]
    struct Registered(&'static str, bool);

    /// The plan [`super::Follower::move_to`] makes of a move from
    /// `previous` to `elements` with the group `extended`: the elements it
    /// adds the group to and those it removes it from.
    fn plan(
        previous: Vec<Registered>,
        elements: &[&'static str],
        extended: bool,
    ) -> (Vec<&'static str>, Vec<&'static str>) {
        let (each, removed) = plan_move(previous, elements.to_vec(), |registered, element| {
            registered.0 == *element && registered.1 == extended
        });
        let added = each
            .into_iter()
            .filter_map(|(element, kept)| kept.is_none().then_some(element))
            .collect();
        (
            added,
            removed.into_iter().map(|registered| registered.0).collect(),
        )
    }

    #[test]
    fn a_move_to_the_element_already_followed_makes_no_call() {
        assert_eq!(
            plan(vec![Registered("doc", true)], &["doc"], true),
            (vec![], vec![])
        );
    }

    #[test]
    fn a_move_to_a_new_element_adds_there_and_removes_from_the_old_one() {
        assert_eq!(
            plan(vec![Registered("doc", true)], &["ok"], false),
            (vec!["ok"], vec!["doc"])
        );
    }

    #[test]
    fn a_move_to_the_same_element_with_the_other_group_replaces_the_group() {
        assert_eq!(
            plan(vec![Registered("doc", false)], &["doc"], true),
            (vec!["doc"], vec!["doc"])
        );
    }

    #[test]
    fn a_move_to_nothing_removes_every_group() {
        assert_eq!(
            plan(
                vec![Registered("doc", false), Registered("ok", false)],
                &[],
                false
            ),
            (vec![], vec!["doc", "ok"])
        );
    }

    #[test]
    fn each_previous_registration_is_kept_for_one_element_only() {
        assert_eq!(
            plan(
                vec![Registered("window", false)],
                &["window", "window"],
                false
            ),
            (vec!["window"], vec![])
        );
    }

    fn retarget(id: u64) -> Command {
        Command::Retarget {
            id,
            target: Target {
                scope: Scope::Nothing,
                group: Group::Base,
                also: Vec::new(),
            },
        }
    }

    /// A move queued on the registering thread is skipped for a later move
    /// of the same registration, past other registrations' commands, but
    /// not past a settle or close of its own, which waits for it.
    #[test]
    fn a_move_is_skipped_only_for_a_later_move_of_its_own_registration() {
        let (done, _) = std::sync::mpsc::channel();
        let settle = |id| Command::Settle {
            id,
            done: done.clone(),
        };
        let close = |id| Command::Close {
            id,
            done: done.clone(),
        };
        assert!(superseded(&[retarget(2), settle(2), retarget(1)], 1).is_some());
        assert!(superseded(&[retarget(2)], 1).is_none());
        assert!(superseded(&[settle(1), retarget(1)], 1).is_none());
        assert!(superseded(&[close(1), retarget(1)], 1).is_none());
        assert!(superseded(&[], 1).is_none());
    }

    /// A key takes a second registration while open, and opens anew once
    /// closed, alone or with every key. That the close ends what each made
    /// is the real-API matrix's `ask Follow` cells' to show.
    #[test]
    fn a_key_opens_again_while_open_and_once_closed() {
        use super::Registration;
        const KEY: u64 = 0x6b65_7965_6400_0001;
        let open = || Registration::open(KEY, Vec::new(), Scope::Nothing, Group::Base);
        open().expect("opened");
        open().expect("a second under the same key");
        Registration::close_key(KEY);
        open().expect("opened again once closed");
        Registration::close_every_key();
        open().expect("opened again once every key was closed");
        Registration::close_key(KEY);
    }

    /// What a thread's drop of it says: the thread's name.
    struct Named(std::sync::mpsc::Sender<String>);

    impl Drop for Named {
        fn drop(&mut self) {
            let name = std::thread::current().name().unwrap_or("").to_owned();
            let _ = self.0.send(name);
        }
    }

    /// A keyed open made without waiting prepares what it registers on the
    /// registering thread, which also releases what it held, and answers
    /// its reply once; a queued close and release are made there too.
    #[test]
    fn a_keyed_open_is_prepared_and_answered_on_the_registering_thread() {
        use super::{Keyed, Registration, Reply};
        const KEY: u64 = 0x6b65_7965_6400_0002;
        let (named, dropped) = std::sync::mpsc::channel();
        let held = Named(named.clone());
        let (answered, answers) = std::sync::mpsc::channel();
        let reply = Reply::new(move |result| {
            let _ = answered.send(result.is_ok());
        });
        Registration::open_answering(
            KEY,
            move |_, _| {
                drop(held);
                let parts = Vec::new();
                let (scope, group) = (Scope::Nothing, Group::Base);
                Ok(vec![Keyed {
                    parts,
                    scope,
                    group,
                }])
            },
            reply,
        );
        assert_eq!(answers.recv(), Ok(true));
        assert_eq!(answers.recv().ok(), None, "answered once");
        Registration::close_key_queued(KEY);
        let named = Named(named);
        Registration::release_queued(Box::new(move |_: &MayBlock| drop(named)));
        let threads: Vec<String> = dropped.iter().take(2).collect();
        assert_eq!(
            threads,
            ["verbatim-uia-registrations", "verbatim-uia-registrations"]
        );
    }

    /// A reply dropped unanswered, as when the registering thread ends
    /// before it, answers that it ended.
    #[test]
    fn a_reply_dropped_unanswered_answers_that_the_thread_ended() {
        let (answered, answers) = std::sync::mpsc::channel();
        drop(super::Reply::new(move |result| {
            let _ = answered.send(result.map_err(|error| error.message()));
        }));
        assert_eq!(
            answers.recv(),
            Ok(Err(
                "the UIA registering thread ended before it answered".to_owned()
            ))
        );
    }
}
