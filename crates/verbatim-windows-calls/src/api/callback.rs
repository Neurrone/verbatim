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
use serde::de::SeqAccess;
use serde::ser::SerializeSeq;
use serde::{Deserialize, Serialize};
use verbatim_model::Pid;

use super::{Call, Held, Missed, ObjectRef, Objects, Only, Recorded, Replayed, Source, Writes};
use crate::json::Json;
use crate::object::ObjectId;
use crate::raw::Raw;
use crate::utf16::Utf16;

mod sinks;
pub use sinks::{EventNumbers, ReplayedSink, UiaSink, WinEventSink};

/// A registration's call, as its `typed` line holds it: a call that takes a
/// sink, or makes or ends what a sink is registered in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Registration {
    /// One that takes a sink. Its line holds the hook's or handler's id, which
    /// each `delivered` line of its callbacks names, since Windows may call
    /// back before the call returns; its answer says only whether it was made
    /// (Claude, 2026-12-22).
    Sink {
        /// The call, as it is asked for.
        asked: Asked,
        /// The hook's or the handler's id.
        id: ObjectId,
    },
    /// [`UiaEventApi::create_event_handler_group`].
    UiaGroup {},
    /// [`UiaEventApi::add_event_handler_group`].
    UiaAddGroup {
        /// The element.
        element: ObjectId,
        /// The group.
        group: ObjectId,
    },
    /// [`UiaEventApi::remove_event_handler_group`].
    UiaRemoveGroup {
        /// The element.
        element: ObjectId,
        /// The group.
        group: ObjectId,
    },
    /// [`UiaEventApi::remove_focus_handler`].
    UiaRemoveFocus {
        /// The handler.
        handler: ObjectId,
    },
}

/// What is asked of a call that takes a sink, by which the replay finds its
/// line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Asked {
    /// [`WinEventApi::set_win_event_hook`].
    WinEvent {
        /// The event hooked: `eventMin` and `eventMax` both.
        event: u32,
        /// The processes it is scoped to.
        process: HookScope,
    },
    /// [`UiaEventApi::add_handler`].
    UiaHandler {
        /// The group it is added to.
        group: ObjectId,
        /// What it is added for, and over what.
        handled: Handled,
        /// The cache request its events' senders are filled by, which
        /// names the cache's ids.
        request: ObjectId,
        /// The registration of the plan's it is added for.
        route: Route,
    },
    /// [`UiaEventApi::add_focus_handler`].
    UiaFocus {
        /// The cache request the focus's elements are filled by.
        request: ObjectId,
    },
}

impl Registration {
    /// Whether it acts, as each method of an API's list declares it: none
    /// does, since a registration changes only what this process hears, and
    /// what it hears is delivered through it.
    #[must_use]
    pub const fn acts(&self) -> bool {
        match self {
            Self::Sink { .. }
            | Self::UiaGroup {}
            | Self::UiaAddGroup { .. }
            | Self::UiaRemoveGroup { .. }
            | Self::UiaRemoveFocus { .. } => false,
        }
    }

    /// The method's name, which a line's call writes after `registration`.
    #[must_use]
    pub const fn method(&self) -> &'static str {
        match self {
            Self::Sink { asked, .. } => match asked {
                Asked::WinEvent { .. } => "win_event",
                Asked::UiaHandler { .. } => "uia_handler",
                Asked::UiaFocus { .. } => "uia_focus",
            },
            Self::UiaGroup {} => "uia_group",
            Self::UiaAddGroup { .. } => "uia_add_group",
            Self::UiaRemoveGroup { .. } => "uia_remove_group",
            Self::UiaRemoveFocus { .. } => "uia_remove_focus",
        }
    }

    /// Writes its arguments into `seq`, in their declared order.
    ///
    /// # Errors
    ///
    /// An argument cannot be written.
    pub(crate) fn write_args<Q: SerializeSeq>(&self, seq: &mut Q) -> Result<(), Q::Error> {
        match self {
            Self::Sink { asked, id } => {
                match asked {
                    Asked::WinEvent { event, process } => {
                        seq.serialize_element(event)?;
                        seq.serialize_element(process)?;
                    }
                    Asked::UiaHandler {
                        group,
                        handled,
                        request,
                        route,
                    } => {
                        seq.serialize_element(group)?;
                        seq.serialize_element(handled)?;
                        seq.serialize_element(request)?;
                        seq.serialize_element(route)?;
                    }
                    Asked::UiaFocus { request } => seq.serialize_element(request)?,
                }
                seq.serialize_element(id)
            }
            Self::UiaGroup {} => Ok(()),
            Self::UiaAddGroup { element, group } | Self::UiaRemoveGroup { element, group } => {
                seq.serialize_element(element)?;
                seq.serialize_element(group)
            }
            Self::UiaRemoveFocus { handler } => seq.serialize_element(handler),
        }
    }

    /// The registration `method` names, its arguments `seq`'s next
    /// elements; none when no registration has that name.
    ///
    /// # Errors
    ///
    /// An argument is missing or not of its type.
    pub(crate) fn read_args<'de, Q: SeqAccess<'de>>(
        method: &str,
        seq: &mut Q,
    ) -> Result<Option<Self>, Q::Error> {
        fn next<'de, T: Deserialize<'de>, Q: SeqAccess<'de>>(
            seq: &mut Q,
            what: &str,
        ) -> Result<T, Q::Error> {
            seq.next_element()?.ok_or_else(|| {
                <Q::Error as serde::de::Error>::custom(format!(
                    "a registration lacks its argument {what}"
                ))
            })
        }
        let asked = match method {
            "win_event" => Some(Asked::WinEvent {
                event: next(seq, "event")?,
                process: next(seq, "process")?,
            }),
            "uia_handler" => Some(Asked::UiaHandler {
                group: next(seq, "group")?,
                handled: next(seq, "handled")?,
                request: next(seq, "request")?,
                route: next(seq, "route")?,
            }),
            "uia_focus" => Some(Asked::UiaFocus {
                request: next(seq, "request")?,
            }),
            _ => None,
        };
        if let Some(asked) = asked {
            let id = next(seq, "id")?;
            return Ok(Some(Self::Sink { asked, id }));
        }
        Ok(Some(match method {
            "uia_group" => Self::UiaGroup {},
            "uia_add_group" => Self::UiaAddGroup {
                element: next(seq, "element")?,
                group: next(seq, "group")?,
            },
            "uia_remove_group" => Self::UiaRemoveGroup {
                element: next(seq, "element")?,
                group: next(seq, "group")?,
            },
            "uia_remove_focus" => Self::UiaRemoveFocus {
                handler: next(seq, "handler")?,
            },
            _ => return Ok(None),
        }))
    }

    /// The object its line gives: the hook's or the handler's id of one that
    /// takes a sink.
    #[must_use]
    pub const fn gives(&self) -> Option<ObjectId> {
        match self {
            Self::Sink { id, .. } => Some(*id),
            Self::UiaGroup {}
            | Self::UiaAddGroup { .. }
            | Self::UiaRemoveGroup { .. }
            | Self::UiaRemoveFocus { .. } => None,
        }
    }

    /// The objects its arguments name, each given before it; the one it gives
    /// is [`gives`](Self::gives)'s.
    #[must_use]
    pub fn objects(&self) -> Vec<ObjectId> {
        match self {
            Self::Sink { asked, .. } => match asked {
                Asked::WinEvent { .. } => Vec::new(),
                Asked::UiaHandler { group, request, .. } => vec![*group, *request],
                Asked::UiaFocus { request } => vec![*request],
            },
            Self::UiaGroup {} => Vec::new(),
            Self::UiaAddGroup { element, group } | Self::UiaRemoveGroup { element, group } => {
                vec![*element, *group]
            }
            Self::UiaRemoveFocus { handler } => vec![*handler],
        }
    }

    /// Changes each object its line names by `change`.
    pub fn objects_mut(&mut self, change: &mut dyn FnMut(&mut ObjectId)) {
        match self {
            Self::Sink { asked, id } => {
                match asked {
                    Asked::WinEvent { .. } => {}
                    Asked::UiaHandler { group, request, .. } => {
                        change(group);
                        change(request);
                    }
                    Asked::UiaFocus { request } => change(request),
                }
                change(id);
            }
            Self::UiaGroup {} => {}
            Self::UiaAddGroup { element, group } | Self::UiaRemoveGroup { element, group } => {
                change(element);
                change(group);
            }
            Self::UiaRemoveFocus { handler } => change(handler),
        }
    }

    /// The objects `answer`, its recorded answer, gives: a group's id.
    ///
    /// # Errors
    ///
    /// The answer is not a registration's answer.
    pub fn answered(&self, answer: &Json) -> Result<Vec<ObjectId>, serde_json::Error> {
        match self {
            Self::Sink {
                asked: Asked::WinEvent { .. },
                ..
            } => {
                let _: bool = serde_json::from_str(answer.text())?;
                Ok(Vec::new())
            }
            Self::UiaGroup {} => {
                let made: Result<ObjectId, i32> = serde_json::from_str(answer.text())?;
                Ok(made.into_iter().collect())
            }
            Self::Sink { .. }
            | Self::UiaAddGroup { .. }
            | Self::UiaRemoveGroup { .. }
            | Self::UiaRemoveFocus { .. } => {
                let _: Result<(), i32> = serde_json::from_str(answer.text())?;
                Ok(Vec::new())
            }
        }
    }
}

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
}

impl<E> UiaCallback<E> {
    /// Its sender.
    pub const fn sender(&self) -> &E {
        match self {
            Self::Focus { sender }
            | Self::Event { sender, .. }
            | Self::Property { sender, .. }
            | Self::Structure { sender, .. }
            | Self::Notification { sender, .. } => sender,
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
pub trait WinEventApi: Objects {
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
            recorder.delivered(id, &mut || Callback::Msaa(callback), number, Only(()));
            sink.numbered(callback, number);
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
pub trait UiaEventApi: Objects {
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
        if let Some(sender_id) = sender.id() {
            recorder.delivered(
                id,
                &mut || Callback::Uia(shape.clone().with_sender(sender_id).0),
                number,
                Only(()),
            );
        }
        sink.numbered(shape.with_sender(sender).0, number);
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
    A: UiaEventApi<Sink = UiaSink<<A as Objects>::Element>>,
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
