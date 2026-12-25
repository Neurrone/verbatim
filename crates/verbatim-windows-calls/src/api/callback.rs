//! Callbacks: a registration takes a sink for its callbacks, and the sink
//! receives each as a typed value. [`Recorded`] wraps the sink, so that each
//! delivery writes its `delivered` line, naming the registration and the
//! event's number, before it is handed on; [`Replayed`] keeps the sink by the
//! registration's recording id, so that the replay delivers each recorded
//! callback into it with the number its line holds.
//!
//! A live sink numbers each event from its reader's one count
//! ([`EventNumbers`]) as the platform enters it, before the `delivered`
//! line is written, so the line holds the number the callback took and two
//! callbacks entering together on two threads cannot be replayed with each
//! other's (Claude, 2026-12-20).
//!
//! A registration is not declared by `api!`, since a sink is no shape: its
//! call and its two implementations are written here, beside the module's
//! macro, and so are only this module's. UI Automation's are its event
//! handler groups, the handlers added to them and its focus handler
//! ([`UiaEventApi`]); each handler's call names the plan's registration it
//! is for ([`Route`]), so the replay matches it to the recorded one.

use super::uia::UiaPropertyId;
use serde::{Deserialize, Serialize};
use verbatim_model::Pid;

use super::{
    Call, Held, Missed, Misses, ObjectRef, Only, Recorded, Replayed, Source, UiaObjects, Writes,
};
use crate::json::Json;
use crate::object::ObjectId;
use crate::raw::Raw;
use crate::utf16::Utf16;

mod registration;
mod sinks;
pub use registration::{Asked, Registration};
pub use sinks::{EventNumbers, ReplayedSink, UiaSink, WinEventSink};

use std::num::NonZeroU64;

/// Which of a reader's registrations a UI Automation handler is added for,
/// so that the replay matches each handler to the one recorded for the same
/// registration (the amendment's "The registration plan and its routing").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Route {
    /// The listener's registration over the desktop.
    Desktop,
    /// An outpost's follow under request `number`, of an element whose
    /// nearest window is `window`.
    Follow {
        /// The follow's request number.
        number: u64,
        /// The element's nearest window, its handle's value.
        window: isize,
    },
}

/// A tree scope (`TreeScope`), of those a handler listens over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreeScope {
    /// `TreeScope_Element`.
    Element,
    /// `TreeScope_Subtree`.
    Subtree,
}

/// What a UI Automation handler in a group is added for, and over what.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Handled {
    /// `AddAutomationEventHandler` of `event`.
    Event {
        /// The event's id.
        event: i32,
        /// Over what.
        scope: TreeScope,
    },
    /// `AddPropertyChangedEventHandler` of `properties`.
    Properties {
        /// The properties' ids.
        properties: Vec<UiaPropertyId>,
        /// Over what.
        scope: TreeScope,
    },
    /// `AddStructureChangedEventHandler`.
    Structure {
        /// Over what.
        scope: TreeScope,
    },
    /// `AddNotificationEventHandler`.
    Notification {
        /// Over what.
        scope: TreeScope,
    },
    /// `AddActiveTextPositionChangedEventHandler`.
    ActiveTextPosition {
        /// Over what.
        scope: TreeScope,
    },
}

/// A UI Automation handler's invocation, its sender an object of the API's,
/// `E`: an element, or in the recording its id. An invocation with no sender
/// is dropped where it arrives, as it names nothing to read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum UiaCallback<E> {
    /// `HandleFocusChangedEvent`.
    Focus {
        /// The element given the focus.
        sender: E,
    },
    /// `HandleAutomationEvent`.
    Event {
        /// The sender.
        sender: E,
        /// The event's id.
        event: i32,
    },
    /// `HandlePropertyChangedEvent`, with the new value raw.
    Property {
        /// The sender.
        sender: E,
        /// The property's id.
        property: UiaPropertyId,
        /// The new value, as its `VARIANT`.
        value: Raw,
    },
    /// `HandleStructureChangedEvent`.
    Structure {
        /// The sender.
        sender: E,
        /// The change's type (`StructureChangeType`).
        change: i32,
    },
    /// `HandleNotificationEvent`.
    Notification {
        /// The sender.
        sender: E,
        /// `NotificationKind`.
        kind: i32,
        /// `NotificationProcessing`.
        processing: i32,
        /// The display string.
        display: Utf16,
        /// The activity id.
        activity: Utf16,
    },
    /// `HandleActiveTextPositionChangedEvent`, without the text range it
    /// carries, which no other process can use.
    ActiveTextPosition {
        /// The sender.
        sender: E,
    },
}

impl<E> UiaCallback<E> {
    /// Its sender.
    pub const fn sender(&self) -> &E {
        match self {
            Self::Focus { sender }
            | Self::Event { sender, .. }
            | Self::Property { sender, .. }
            | Self::Structure { sender, .. }
            | Self::Notification { sender, .. }
            | Self::ActiveTextPosition { sender } => sender,
        }
    }

    /// The same invocation with its sender `to`, and the sender it had.
    pub fn with_sender<T>(self, to: T) -> (UiaCallback<T>, E) {
        match self {
            Self::Focus { sender } => (UiaCallback::Focus { sender: to }, sender),
            Self::Event { sender, event } => (UiaCallback::Event { sender: to, event }, sender),
            Self::Property {
                sender,
                property,
                value,
            } => (
                UiaCallback::Property {
                    sender: to,
                    property,
                    value,
                },
                sender,
            ),
            Self::Structure { sender, change } => {
                (UiaCallback::Structure { sender: to, change }, sender)
            }
            Self::Notification {
                sender,
                kind,
                processing,
                display,
                activity,
            } => (
                UiaCallback::Notification {
                    sender: to,
                    kind,
                    processing,
                    display,
                    activity,
                },
                sender,
            ),
            Self::ActiveTextPosition { sender } => {
                (UiaCallback::ActiveTextPosition { sender: to }, sender)
            }
        }
    }
}

/// An MSAA callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum MsaaCallback {
    /// A `WinEvent`, with the arguments the hook procedure was given
    /// beside its hook, which is the registration the sink was given to.
    WinEvent {
        /// `event`.
        event: u32,
        /// `hwnd`, its handle's value.
        window: isize,
        /// `idObject`.
        object: i32,
        /// `idChild`.
        child: i32,
        /// `idEventThread`.
        thread: u32,
        /// `dwmsEventTime`.
        time: u32,
    },
}

/// A callback of any API, as its `delivered` line holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Callback {
    /// An MSAA callback.
    Msaa(MsaaCallback),
    /// A UI Automation handler's invocation, its sender a new object.
    Uia(UiaCallback<ObjectId>),
}

impl Callback {
    /// The objects it gives: a UI Automation callback's sender; none for a
    /// `WinEvent`, which names its objects by their ids.
    #[must_use]
    pub fn objects(&self) -> Vec<ObjectId> {
        match self {
            Self::Msaa(MsaaCallback::WinEvent { .. }) => Vec::new(),
            Self::Uia(callback) => vec![*callback.sender()],
        }
    }
}

/// The processes a `WinEvent` hook is scoped to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookScope {
    /// Every process: `idProcess` 0.
    AllProcesses,
    /// This process alone.
    One(Pid),
}

/// MSAA's registration: `SetWinEventHook`, out of context, on the calling
/// thread, which must run a message loop for the hook's events to arrive.
pub trait WinEventApi: Misses {
    /// A hook set, removed when it is dropped, on the thread that set it.
    type Hook: std::fmt::Debug;

    /// `SetWinEventHook` of `event` alone, scoped to `process`, each event handed to `sink` on this thread: the hook, or
    /// none when Windows refused it, which it gives no reason for.
    ///
    /// # Errors
    ///
    /// Only a replayed call, when the recording does not answer it.
    fn set_win_event_hook(
        &mut self,
        event: u32,
        process: HookScope,
        sink: WinEventSink,
    ) -> Result<Option<Self::Hook>, Self::Miss>;
}

/// A hook is set straight through the gate: a registration is no counted
/// call.
impl<A: WinEventApi, C> WinEventApi for super::Gated<A, C> {
    type Hook = A::Hook;

    fn set_win_event_hook(
        &mut self,
        event: u32,
        process: HookScope,
        sink: WinEventSink,
    ) -> Result<Option<Self::Hook>, Self::Miss> {
        self.api.set_win_event_hook(event, process, sink)
    }
}

impl<A: WinEventApi> WinEventApi for Recorded<A> {
    type Hook = Held<A::Hook>;

    /// Records the registration's call, which holds the hook's id, and whether
    /// Windows made it. The id is minted before the call, so that the sink it
    /// wraps names the hook in each `delivered` line it writes before handing
    /// the callback on.
    fn set_win_event_hook(
        &mut self,
        event: u32,
        process: HookScope,
        sink: WinEventSink,
    ) -> Result<Option<Self::Hook>, Self::Miss> {
        let (api, recorder) = self.parts();
        let (id, typed) = registering(recorder, || Some(Asked::WinEvent { event, process }));
        let wrapped = WinEventSink::new(sink.numbers(), move |callback, number| {
            let line = recorder.delivered(id, &mut || Callback::Msaa(callback), number, Only(()));
            run(recorder, line, || sink.numbered(callback, number))
        });
        let made = api.set_win_event_hook(event, process, wrapped)?;
        let held = made.map(|hook| Held {
            inner: hook,
            named: id,
            recorder,
        });
        if let Some(call) = typed {
            recorder.returned(call, Json::of(&held.is_some()), Only(()));
        }
        Ok(held)
    }
}

/// UI Automation's registrations: event handler groups, the handlers added
/// to them, each with a sink, and the focus handler, on the client of the
/// thread that makes them, the registration thread.
pub trait UiaEventApi: UiaObjects {
    /// An event handler group (`IUIAutomationEventHandlerGroup`).
    type Group: std::fmt::Debug;
    /// A handler added to a group, which the group holds.
    type Handler: std::fmt::Debug;
    /// A focus handler registered on the client.
    type Focus: std::fmt::Debug;
    /// Where a handler's invocations go.
    type Sink;

    /// `CreateEventHandlerGroup`. Local.
    ///
    /// # Errors
    ///
    /// Only a replayed call, when the recording does not answer it.
    fn create_event_handler_group(&mut self) -> Result<Result<Self::Group, i32>, Self::Miss>;

    /// Adds to `group` a handler of what `handled` says, its events'
    /// senders filled by `request`, each invocation handed to `sink`, for
    /// the plan's registration `route`. Local: nothing is registered until
    /// the group is.
    ///
    /// # Errors
    ///
    /// Only a replayed call, when the recording does not answer it.
    fn add_handler(
        &mut self,
        group: &Self::Group,
        handled: &Handled,
        request: &Self::Request,
        route: Route,
        sink: Self::Sink,
    ) -> Result<Result<Self::Handler, i32>, Self::Miss>;

    /// `AddEventHandlerGroup` of `group` on `element`.
    ///
    /// # Errors
    ///
    /// Only a replayed call, when the recording does not answer it.
    fn add_event_handler_group(
        &mut self,
        element: &Self::Element,
        group: &Self::Group,
    ) -> Result<Result<(), i32>, Self::Miss>;

    /// `RemoveEventHandlerGroup` of `group` from `element`.
    ///
    /// # Errors
    ///
    /// Only a replayed call, when the recording does not answer it.
    fn remove_event_handler_group(
        &mut self,
        element: &Self::Element,
        group: &Self::Group,
    ) -> Result<Result<(), i32>, Self::Miss>;

    /// `AddFocusChangedEventHandler`, the focus's elements filled by
    /// `request`, each invocation handed to `sink`.
    ///
    /// # Errors
    ///
    /// Only a replayed call, when the recording does not answer it.
    fn add_focus_handler(
        &mut self,
        request: &Self::Request,
        sink: Self::Sink,
    ) -> Result<Result<Self::Focus, i32>, Self::Miss>;

    /// `RemoveFocusChangedEventHandler`.
    ///
    /// # Errors
    ///
    /// Only a replayed call, when the recording does not answer it.
    fn remove_focus_handler(&mut self, focus: &Self::Focus) -> Result<Result<(), i32>, Self::Miss>;
}

/// Runs `sink` inside the callback whose `delivered` line is `line`, and writes
/// its `refused` line if it dropped it. The callback is left as this returns
/// or unwinds.
fn run(
    recorder: &'static dyn Writes,
    line: Option<NonZeroU64>,
    sink: impl FnOnce() -> Result<(), super::Refusal>,
) -> Result<(), super::Refusal> {
    /// The callback under way, left as this is dropped.
    struct Running(&'static dyn Writes, NonZeroU64);
    impl Drop for Running {
        fn drop(&mut self) {
            self.0.left(self.1, Only(()));
        }
    }
    let running = line.map(|line| Running(recorder, line));
    let read = sink();
    if let (Some(_), Err(why)) = (&running, read) {
        recorder.refused(why, Only(()));
    }
    read
}

/// `sink`, wrapped so that each invocation writes its `delivered` line,
/// naming the handler `id` and its sender by a new id, before it is handed
/// on with the sender held under that id.
fn recorded_sink<E: 'static>(
    sink: UiaSink<Held<E>>,
    id: ObjectRef,
    recorder: &'static dyn Writes,
) -> UiaSink<E> {
    UiaSink::new(sink.numbers(), move |callback: UiaCallback<E>, number| {
        let (shape, sender) = callback.with_sender(());
        let sender = Held::minted(sender, recorder);
        let line = sender.id().and_then(|sender_id| {
            recorder.delivered(
                id,
                &mut || Callback::Uia(shape.clone().with_sender(sender_id).0),
                number,
                Only(()),
            )
        });
        run(recorder, line, || {
            sink.numbered(shape.with_sender(sender).0, number)
        })
    })
}

/// Mints the id of what the call `asked` gives is to register, and writes that
/// call's line, which holds it: the id, and the line's number, if one was
/// written.
fn registering(
    recorder: &'static dyn Writes,
    asked: impl Fn() -> Option<Asked>,
) -> (ObjectRef, Option<std::num::NonZeroU64>) {
    let named = recorder.mint(Only(()));
    let typed = recorder.typed(
        &mut || {
            let ObjectRef::Id { object: id, .. } = named else {
                return None;
            };
            let asked = asked()?;
            Some(Call::Registration(Registration::Sink { asked, id }))
        },
        Only(()),
    );
    (named, typed)
}

/// Writes the answer to the call whose line is `typed`, which holds the id of
/// what it registered: whether Windows did, or its code.
fn write_registered<T>(
    recorder: &'static dyn Writes,
    typed: Option<std::num::NonZeroU64>,
    made: &Result<T, i32>,
) {
    if let Some(call) = typed {
        let made = made.as_ref().map(|_| ()).map_err(|code| *code);
        recorder.returned(call, Json::of(&made), Only(()));
    }
}

/// Writes the answer `made` to the call whose line is `typed`, an object
/// it made named by its id; nothing when the call or the object has no id,
/// its thread's recording stopped.
fn write_made<T>(
    recorder: &'static dyn Writes,
    typed: Option<std::num::NonZeroU64>,
    made: &Result<Held<T>, i32>,
) {
    let wire: Option<Result<ObjectId, i32>> = match made {
        Ok(held) => held.id().map(Ok),
        Err(code) => Some(Err(*code)),
    };
    if let (Some(call), Some(wire)) = (typed, wire) {
        recorder.returned(call, Json::of(&wire), Only(()));
    }
}

impl<A> UiaEventApi for Recorded<A>
where
    A: UiaEventApi<Sink = UiaSink<<A as UiaObjects>::Element>>,
    A::Element: 'static,
{
    type Group = Held<A::Group>;
    type Handler = Held<A::Handler>;
    type Focus = Held<A::Focus>;
    type Sink = UiaSink<Held<A::Element>>;

    fn create_event_handler_group(&mut self) -> Result<Result<Self::Group, i32>, Self::Miss> {
        let (api, recorder) = self.parts();
        let call = Call::Registration(Registration::UiaGroup {});
        let typed = recorder.typed(&mut || Some(call.clone()), Only(()));
        let made = api
            .create_event_handler_group()?
            .map(|group| Held::minted(group, recorder));
        write_made(recorder, typed, &made);
        Ok(made)
    }

    /// Records the handler's call, which holds the handler's id, and its
    /// answer, as [`WinEventApi::set_win_event_hook`] records a hook's.
    fn add_handler(
        &mut self,
        group: &Self::Group,
        handled: &Handled,
        request: &Self::Request,
        route: Route,
        sink: Self::Sink,
    ) -> Result<Result<Self::Handler, i32>, Self::Miss> {
        let (api, recorder) = self.parts();
        let (id, typed) = registering(recorder, || {
            Some(Asked::UiaHandler {
                group: group.id()?,
                handled: handled.clone(),
                request: request.id()?,
                route,
            })
        });
        let wrapped = recorded_sink(sink, id, recorder);
        let made = api
            .add_handler(&group.inner, handled, &request.inner, route, wrapped)?
            .map(|handler| Held {
                inner: handler,
                named: id,
                recorder,
            });
        write_registered(recorder, typed, &made);
        Ok(made)
    }

    fn add_event_handler_group(
        &mut self,
        element: &Self::Element,
        group: &Self::Group,
    ) -> Result<Result<(), i32>, Self::Miss> {
        let (api, recorder) = self.parts();
        let typed = recorder.typed(
            &mut || {
                Some(Call::Registration(Registration::UiaAddGroup {
                    element: element.id()?,
                    group: group.id()?,
                }))
            },
            Only(()),
        );
        let made = api.add_event_handler_group(&element.inner, &group.inner)?;
        if let Some(call) = typed {
            recorder.returned(call, Json::of(&made), Only(()));
        }
        Ok(made)
    }

    fn remove_event_handler_group(
        &mut self,
        element: &Self::Element,
        group: &Self::Group,
    ) -> Result<Result<(), i32>, Self::Miss> {
        let (api, recorder) = self.parts();
        let typed = recorder.typed(
            &mut || {
                Some(Call::Registration(Registration::UiaRemoveGroup {
                    element: element.id()?,
                    group: group.id()?,
                }))
            },
            Only(()),
        );
        let made = api.remove_event_handler_group(&element.inner, &group.inner)?;
        if let Some(call) = typed {
            recorder.returned(call, Json::of(&made), Only(()));
        }
        Ok(made)
    }

    /// As [`UiaEventApi::add_handler`] records a handler.
    fn add_focus_handler(
        &mut self,
        request: &Self::Request,
        sink: Self::Sink,
    ) -> Result<Result<Self::Focus, i32>, Self::Miss> {
        let (api, recorder) = self.parts();
        let (id, typed) = registering(recorder, || {
            Some(Asked::UiaFocus {
                request: request.id()?,
            })
        });
        let wrapped = recorded_sink(sink, id, recorder);
        let made = api
            .add_focus_handler(&request.inner, wrapped)?
            .map(|focus| Held {
                inner: focus,
                named: id,
                recorder,
            });
        write_registered(recorder, typed, &made);
        Ok(made)
    }

    fn remove_focus_handler(&mut self, focus: &Self::Focus) -> Result<Result<(), i32>, Self::Miss> {
        let (api, recorder) = self.parts();
        let typed = recorder.typed(
            &mut || {
                Some(Call::Registration(Registration::UiaRemoveFocus {
                    handler: focus.id()?,
                }))
            },
            Only(()),
        );
        let made = api.remove_focus_handler(&focus.inner)?;
        if let Some(call) = typed {
            recorder.returned(call, Json::of(&made), Only(()));
        }
        Ok(made)
    }
}

impl<S: Source> Replayed<S> {
    /// Registers `sink` by the call `asked` gives: kept under the id its line
    /// holds before the call is answered, as Windows holds it, so that a
    /// callback reaches it whether or not the call returned.
    fn handler(
        &mut self,
        asked: Asked,
        sink: ReplayedSink,
    ) -> Result<Result<ObjectId, i32>, Missed> {
        let id = self.registering(&asked)?;
        self.source_mut().handled(id, sink);
        let made: Result<(), i32> =
            self.answer(&Call::Registration(Registration::Sink { asked, id }))?;
        Ok(made.map(|()| id))
    }
}

impl<S: Source> UiaEventApi for Replayed<S> {
    type Group = ObjectId;
    type Handler = ObjectId;
    type Focus = ObjectId;
    type Sink = ReplayedSink;

    fn create_event_handler_group(&mut self) -> Result<Result<ObjectId, i32>, Missed> {
        self.answer(&Call::Registration(Registration::UiaGroup {}))
    }

    /// Gives the sink to the source under the handler's id, as the line of its
    /// call holds it, and answers the call from the recording.
    fn add_handler(
        &mut self,
        group: &ObjectId,
        handled: &Handled,
        request: &ObjectId,
        route: Route,
        sink: ReplayedSink,
    ) -> Result<Result<ObjectId, i32>, Missed> {
        self.handler(
            Asked::UiaHandler {
                group: *group,
                handled: handled.clone(),
                request: *request,
                route,
            },
            sink,
        )
    }

    fn add_event_handler_group(
        &mut self,
        element: &ObjectId,
        group: &ObjectId,
    ) -> Result<Result<(), i32>, Missed> {
        self.answer(&Call::Registration(Registration::UiaAddGroup {
            element: *element,
            group: *group,
        }))
    }

    fn remove_event_handler_group(
        &mut self,
        element: &ObjectId,
        group: &ObjectId,
    ) -> Result<Result<(), i32>, Missed> {
        self.answer(&Call::Registration(Registration::UiaRemoveGroup {
            element: *element,
            group: *group,
        }))
    }

    /// As [`UiaEventApi::add_handler`] replays a handler.
    fn add_focus_handler(
        &mut self,
        request: &ObjectId,
        sink: ReplayedSink,
    ) -> Result<Result<ObjectId, i32>, Missed> {
        self.handler(Asked::UiaFocus { request: *request }, sink)
    }

    fn remove_focus_handler(&mut self, focus: &ObjectId) -> Result<Result<(), i32>, Missed> {
        self.answer(&Call::Registration(Registration::UiaRemoveFocus {
            handler: *focus,
        }))
    }
}

impl<S: Source> WinEventApi for Replayed<S> {
    type Hook = ObjectId;

    /// Gives the sink to the source under the hook's id, as the line of its
    /// call holds it, and answers the call from the recording.
    fn set_win_event_hook(
        &mut self,
        event: u32,
        process: HookScope,
        sink: WinEventSink,
    ) -> Result<Option<ObjectId>, Self::Miss> {
        let asked = Asked::WinEvent { event, process };
        let id = self.registering(&asked)?;
        self.source_mut().hooked(id, sink);
        let set: bool = self.answer(&Call::Registration(Registration::Sink { asked, id }))?;
        Ok(set.then_some(id))
    }
}
