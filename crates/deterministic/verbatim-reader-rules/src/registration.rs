//! What a root has registered for events: made on the process's
//! registration thread, which waits on each call, so that no worker waits
//! for a registration. The root asks
//! with an effect of its role's and takes the answer as an input; each
//! registration has the one answer, which its process gives even when the
//! registration thread ends before it. The listener registers for the
//! desktop's events ([`crate::role::ListenerAsks::RegisterDesktop`]), an
//! outpost for a follow's ([`Following`]).
//!
//! The plan of what each registration listens for, the calls that make it
//! through the API ([`Registrar`]), what the thread does with each thing it
//! is asked ([`Serving`]), and the routing of each handler's
//! invocation to what its callback hands the root ([`Of`], [`heard`]) are
//! here, so that the replay makes the registrations and routes each
//! recorded invocation as the live registration thread and callbacks do.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::num::NonZeroU64;
use verbatim_log::{self as log, Category};
use verbatim_windows_calls::api::uia::{TreeStep, UiaPropertyId};

use verbatim_model::objects::{ElementKey, FollowGroup, RuntimeId};
use verbatim_model::{TraceId, WindowHandle};
use verbatim_protocol::peer::tell::EVENT_KINDS;
use verbatim_protocol::peer::window::TellWindow;
use verbatim_protocol::peer::{EventKind, RequestNumber, Teller};

use crate::event_source::{Source as KindSource, source};
use verbatim_windows_calls::api::{
    Handled, Missed, Route, TreeScope, UiaCallback, UiaEventApi, Witnessed,
};

use crate::answers::{self, Api};
use crate::event::{Brought, FOLLOWED, Heard, Listened, NotHeard, uia_cache, uia_heard};
use crate::platform::{Apis, Call, CallError, CallErrorExt as _, CallbackApis, GoneBy};
use crate::role::FollowRegistered;
use crate::run::Followed;
use crate::saved::{Saved, Unrestorable, Unsaved};
use verbatim_window_facts::{WindowReads, acceptance};

/// An outpost's follow to register: the events of each of its elements, judged by
/// its nearest window, for a group, under the follow's number.
#[derive(Debug, serde::Serialize)]
pub struct Following {
    /// The follow's request.
    pub number: RequestNumber,
    /// The focus and the parent followed with it, as the reading worker read
    /// them, or none, which registers nothing.
    pub followed: Option<Followed>,
    /// Their group.
    pub group: FollowGroup,
    /// The trace the follow was asked for.
    pub trace: TraceId,
}

/// What an outpost's callback hands its root: an event of an element it
/// follows under request `number`, with the facts of its nearest window.
/// The listener's callbacks hand the event alone.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(deserialize = "E: crate::saved::Element"))]
pub struct FollowHeard<E> {
    /// The follow's request.
    pub number: RequestNumber,
    /// The facts of the followed element's nearest window.
    pub window: TellWindow,
    /// The event.
    pub heard: Heard<E>,
}

/// Whom a registration's events are about, which names what its callbacks
/// hand the root.
pub trait Of: Copy {
    /// What a callback hands the root, of elements `E`.
    type Delivered<E>;

    /// The registration its handlers are added for.
    fn route(self) -> Route;

    /// The registration `route` names, for a restored handler's sink; none
    /// for a route no registration of this kind has.
    fn routed(route: Route) -> Option<Self>;

    /// Builds what was heard of `sender`, an event that began `trace`, on the callback's thread, with no
    /// call into the application: the sender's properties come from the
    /// event's cache, and a follow's window is the one its registration was
    /// given, whose facts are window functions'.
    ///
    /// # Errors
    ///
    /// Why the event is not heard.
    fn heard<P: CallbackApis + Witnessed>(
        self,
        api: &mut P,
        kind: EventKind,
        sender: P::Element,
        brought: Brought,
        trace: TraceId,
    ) -> Result<Self::Delivered<P::Element>, NotHeard>;
}

/// The desktop's registration, the listener's.
#[derive(Clone, Copy, Debug)]
pub struct Desktop;

impl Of for Desktop {
    type Delivered<E> = Listened<E>;

    fn route(self) -> Route {
        Route::Desktop
    }

    fn routed(route: Route) -> Option<Self> {
        match route {
            Route::Desktop => Some(Self),
            Route::Follow { .. } => None,
        }
    }

    fn heard<P: CallbackApis + Witnessed>(
        self,
        api: &mut P,
        kind: EventKind,
        sender: P::Element,
        brought: Brought,
        trace: TraceId,
    ) -> Result<Listened<P::Element>, NotHeard> {
        uia_heard(api, kind, (sender, None), brought, trace).map(Listened::Uia)
    }
}

/// An outpost's follow, by its request, of an element in this nearest
/// window.
#[derive(Clone, Copy, Debug)]
pub struct Follow(pub RequestNumber, pub WindowHandle);

impl Of for Follow {
    type Delivered<E> = FollowHeard<E>;

    fn route(self) -> Route {
        let Self(number, window) = self;
        Route::Follow {
            number: number.0.get(),
            window: isize::from(window),
        }
    }

    fn routed(route: Route) -> Option<Self> {
        let Route::Follow { number, window } = route else {
            return None;
        };
        let number = RequestNumber(NonZeroU64::new(number)?);
        let window = WindowHandle::try_from(u64::from_ne_bytes(window.to_ne_bytes())).ok()?;
        Some(Self(number, window))
    }

    fn heard<P: CallbackApis + Witnessed>(
        self,
        api: &mut P,
        kind: EventKind,
        sender: P::Element,
        brought: Brought,
        trace: TraceId,
    ) -> Result<FollowHeard<P::Element>, NotHeard> {
        let Self(number, window) = self;
        let facts = acceptance(&mut WindowReads::new(api), window).map_err(|miss| {
            CallError::Missed(miss.into()).into_message("a followed event's window facts")
        });
        let heard = uia_heard(api, kind, (sender, Some(window)), brought, trace)?;
        Ok(FollowHeard {
            number,
            window: facts,
            heard,
        })
    }
}

/// What a handler of `of`'s, added to hear events of `kind`, hands the root
/// for `callback`, which began `trace`: the routing every callback runs, live and in replay;
/// none for an invocation it drops, which is logged.
pub(crate) fn heard<P: CallbackApis + Witnessed, O: Of>(
    api: &mut P,
    of: O,
    kind: EventKind,
    callback: UiaCallback<P::Element>,
    trace: TraceId,
) -> Option<O::Delivered<P::Element>> {
    let (sender, brought) = match callback {
        // A property's own handler: the event says that it changed.
        UiaCallback::Property { sender, .. } if kind != EventKind::UiaPropertyChanged => {
            (sender, Brought::Nothing)
        }
        UiaCallback::Focus { sender }
        | UiaCallback::Event { sender, .. }
        | UiaCallback::ActiveTextPosition { sender } => (sender, Brought::Nothing),
        UiaCallback::Property {
            sender, property, ..
        } => {
            let (_, changed) = FOLLOWED.iter().find(|(each, _)| *each == property)?;
            (sender, Brought::Change(*changed))
        }
        UiaCallback::Notification {
            sender,
            kind,
            processing,
            display,
            activity,
        } => {
            let brought = Brought::Notification {
                text: display.lossy(),
                kind,
                processing,
                activity: activity.lossy(),
            };
            (sender, brought)
        }
        UiaCallback::Structure { .. } => {
            log::defect!(
                Category::Uia,
                ?kind,
                "an invocation of a kind the plan registers no handler for; it is dropped"
            );
            return None;
        }
    };
    let made = of.heard(api, kind, sender, brought, trace);
    match made {
        Ok(delivered) => {
            log::debug!(Category::Events, ?kind, "UI Automation event received");
            Some(delivered)
        }
        Err(not) => {
            log_not_heard(kind, not);
            None
        }
    }
}

/// Logs why an event of `kind` is not heard.
fn log_not_heard(kind: EventKind, not: NotHeard) {
    match not {
        NotHeard::NoRuntimeId => {
            log::handled!(Category::Uia, ?kind, "an event's sender has no runtime id");
        }
        NotHeard::NoProcess => {
            log::handled!(
                Category::Uia,
                ?kind,
                "Windows names no process for an event's sender"
            );
        }
        NotHeard::Gone => {
            log::handled!(
                Category::Uia,
                ?kind,
                "an event's sender was gone as its cache was read"
            );
        }
        NotHeard::Unwanted => {
            log::debug!(
                Category::Uia,
                ?kind,
                "an event nothing is done with, by its sender's role, is dropped"
            );
        }
        NotHeard::NoValue => {
            log::handled!(
                Category::Uia,
                ?kind,
                "a progress bar's change has no range value to tell"
            );
        }
        NotHeard::Refused => {
            log::defect!(
                Category::Uia,
                ?kind,
                "a read of an event's cache was refused; the event is dropped"
            );
        }
        // Only a replay misses, and its source listed the miss.
        NotHeard::Missed(_) => {
            log::debug!(
                Category::Uia,
                ?kind,
                "an event whose read the recording does not answer is dropped"
            );
        }
        // Logged as a defect where it was found.
        NotHeard::Defect => {
            log::debug!(
                Category::Uia,
                ?kind,
                "an event whose cache read was a defect is dropped"
            );
        }
    }
}

/// One handler of the plan: the events it hears, what it is added for, and
/// the ids its events' senders are cached with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// The kind of event it hears.
    pub kind: EventKind,
    /// What it is added for, and over what.
    pub handled: Handled,
    /// The ids its cache request asks.
    pub cache: Vec<UiaPropertyId>,
}

/// The ids an event of `kind` is cached with, each once: what [`uia_heard`]
/// reads.
fn cache(kind: EventKind) -> Vec<UiaPropertyId> {
    let mut ids = uia_cache(kind);
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// The handler of UI Automation's events of `kind` over `scope`; `None` for
/// a kind that comes from no one event or property of UI Automation's.
fn event_part(kind: EventKind, scope: TreeScope) -> Option<Part> {
    let handled = match source(kind) {
        KindSource::Uia(event) => Handled::Event { event, scope },
        KindSource::UiaPropertyOf(property) => Handled::Properties {
            properties: vec![property],
            scope,
        },
        KindSource::UiaNotification => Handled::Notification { scope },
        KindSource::UiaActiveTextPosition => Handled::ActiveTextPosition { scope },
        KindSource::WinEvent
        | KindSource::WinEventOfObject
        | KindSource::TerminalSignals
        | KindSource::HungWindow => return None,
    };
    Some(Part {
        kind,
        handled,
        cache: cache(kind),
    })
}

/// The ids the desktop's focus handler caches the focus with.
#[must_use]
pub fn focus_cache() -> Vec<UiaPropertyId> {
    cache(EventKind::UiaFocus)
}

/// The handlers of the desktop's group, the listener's: every kind the
/// table says its global group tells, over the desktop's subtree, as NVDA's
/// `_registerGlobalEventHandlers` (`UIAHandler/__init__.py` 592 to 640). UI
/// Automation's proxies are told not to raise what any handler here or of a
/// follow hears (`verbatim_uia`'s `proxy`).
#[must_use]
pub fn desktop_parts() -> Vec<Part> {
    EVENT_KINDS
        .iter()
        .filter(|kind| kind.entry().teller == Teller::ListenerGlobalGroup)
        .filter_map(|kind| event_part(*kind, TreeScope::Subtree))
        .collect()
}

/// The handlers of a follow's group on an element, by the follow's group:
/// the followed properties' changes in every group; the caret's in all but
/// a console's, whose text and caret changes reach the outpost another
/// way; and the text's only in the extended group.
// TODO(port): a terminal's signals (`Source::TerminalSignals`), with the
// terminal phase.
#[must_use]
pub fn follow_parts(group: FollowGroup) -> Vec<Part> {
    let properties = Part {
        kind: EventKind::UiaPropertyChanged,
        handled: Handled::Properties {
            properties: FOLLOWED.iter().map(|(id, _)| *id).collect(),
            scope: TreeScope::Element,
        },
        cache: cache(EventKind::UiaPropertyChanged),
    };
    let caret = event_part(EventKind::UiaTextSelectionChanged, TreeScope::Element);
    let text = event_part(EventKind::UiaTextChanged, TreeScope::Element);
    let (caret, text) = match group {
        FollowGroup::Base => (caret, None),
        FollowGroup::Extended | FollowGroup::Terminal { console: false } => (caret, text),
        FollowGroup::Terminal { console: true } => (None, None),
    };
    std::iter::once(properties)
        .chain(caret)
        .chain(text)
        .collect()
}

/// What a registration's elements were given, kept until it is removed.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "A::Element: serde::Serialize, A::Group: serde::Serialize, \
                 A::Handler: serde::Serialize, A::Focus: serde::Serialize",
    deserialize = "A::Element: serde::de::DeserializeOwned, A::Group: serde::de::DeserializeOwned, \
                   A::Handler: serde::de::DeserializeOwned, A::Focus: serde::de::DeserializeOwned"
))]
struct Made<A: UiaEventApi> {
    /// The element its group is registered on.
    on: A::Element,
    group: A::Group,
    /// Where its handlers' invocations go.
    route: Route,
    /// The group's handlers, each with the kind it hears, held for their
    /// lives' end with the group.
    handlers: Handlers<A>,
}

/// A group's handlers, each with the kind it hears.
type Handlers<A> = Vec<(EventKind, <A as UiaEventApi>::Handler)>;

/// A live handler of a registration, as the registration part holds it:
/// its kind, its route, and its element's and handler's recording ids,
/// from which a replay's restore seeds the handlers it hears by.
#[derive(Debug)]
pub struct Registration<'a, A: UiaEventApi> {
    /// The kind it hears.
    pub kind: EventKind,
    /// Where its invocations go.
    pub route: Route,
    /// The handler.
    pub handler: Handler<'a, A>,
}

/// A live handler: one of a group, on its element, or the desktop's focus
/// handler, on the client.
#[derive(Debug)]
pub enum Handler<'a, A: UiaEventApi> {
    /// A group's handler, registered on `on`.
    Group {
        /// The element its group is registered on.
        on: &'a A::Element,
        /// The handler.
        handler: &'a A::Handler,
    },
    /// The focus handler.
    Focus(&'a A::Focus),
}

/// The registration thread's registrations, made through the API `A`: the
/// desktop's, with its focus handler; each follow's, by its number; and
/// what a failed removal left live, until the thread ends. Every call is
/// made on the one thread that holds it, as UI Automation asks
/// (`verbatim_uia`'s registering thread says why). Its saved form, the
/// registration part, holds every live registration ([`Registrar::save`]).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "A::Element: serde::Serialize, A::Group: serde::Serialize, \
                 A::Handler: serde::Serialize, A::Focus: serde::Serialize",
    deserialize = "A::Element: serde::de::DeserializeOwned, A::Group: serde::de::DeserializeOwned, \
                   A::Handler: serde::de::DeserializeOwned, A::Focus: serde::de::DeserializeOwned"
))]
pub struct Registrar<A: UiaEventApi> {
    /// The desktop's, the listener's, which its root asks for once.
    desktop: Vec<(Made<A>, A::Focus)>,
    #[serde(with = "crate::saved::pairs")]
    follows: BTreeMap<RequestNumber, Vec<Made<A>>>,
    /// Registrations whose removal failed, still live on the client.
    unremoved: Vec<Made<A>>,
    /// Focus handlers whose removal failed, still live on the client.
    unremoved_focus: Vec<A::Focus>,
}

impl<A: UiaEventApi> Default for Registrar<A> {
    fn default() -> Self {
        Self {
            desktop: Vec::new(),
            follows: BTreeMap::new(),
            unremoved: Vec::new(),
            unremoved_focus: Vec::new(),
        }
    }
}

impl<A: UiaEventApi> Registrar<A> {
    /// Every live handler: the desktop's and each follow's, and those whose
    /// removal failed, still live on the client.
    #[must_use]
    pub fn registrations(&self) -> Vec<Registration<'_, A>> {
        let desktop = self.desktop.iter().map(|(made, _)| made);
        let follows = self.follows.values().flatten();
        let made = desktop.chain(follows).chain(&self.unremoved);
        let grouped = made.flat_map(|made| {
            made.handlers
                .iter()
                .map(move |(kind, handler)| Registration {
                    kind: *kind,
                    route: made.route,
                    handler: Handler::Group {
                        on: &made.on,
                        handler,
                    },
                })
        });
        let desktop_focus = self.desktop.iter().map(|(_, focus)| focus);
        let focus = desktop_focus.chain(&self.unremoved_focus);
        let focus = focus.map(|focus| Registration {
            kind: EventKind::UiaFocus,
            route: Route::Desktop,
            handler: Handler::Focus(focus),
        });
        grouped.chain(focus).collect()
    }
}

impl<A> Registrar<A>
where
    A: UiaEventApi<
            Element: serde::Serialize,
            Group: serde::Serialize,
            Handler: serde::Serialize,
            Focus: serde::Serialize,
        >,
{
    /// The registration part, which the registration thread writes at its
    /// `Checkpoint` item: every live registration, each element, group and
    /// handler as its recording id.
    ///
    /// # Errors
    ///
    /// [`Unsaved`] when a record has no saved form.
    pub fn save(&self) -> Result<Saved, Unsaved> {
        crate::saved::saving(|serializer| serde::Serialize::serialize(self, serializer))
    }
}

impl<A> Registrar<A>
where
    A: UiaEventApi<
            Element: serde::de::DeserializeOwned,
            Group: serde::de::DeserializeOwned,
            Handler: serde::de::DeserializeOwned,
            Focus: serde::de::DeserializeOwned,
        >,
{
    /// The registrations a registration part holds, restored.
    ///
    /// # Errors
    ///
    /// [`Unrestorable`] when `part` is not a registration part.
    pub fn restore(part: &Saved) -> Result<Self, Unrestorable> {
        crate::saved::restore_part(part, |deserializer| {
            serde::Deserialize::deserialize(deserializer)
        })
    }
}

/// A registration's failure as its answer says it.
fn failed(code: i32) -> CallError {
    let error = answers::failure(Api::Uia, code);
    error.log_taken("a registration failed; its maker is answered");
    error
}

/// A call the replay's recording does not answer, which its source listed,
/// passed on as [`CallError::Missed`].
fn missed(miss: impl Into<Missed>) -> CallError {
    CallError::Missed(miss.into())
}

/// A registration call's answer as a step's.
fn made<T, M: Into<Missed>>(read: Result<Result<T, i32>, M>) -> Call<T> {
    match read {
        Ok(Ok(made)) => Ok(made),
        Ok(Err(code)) => Err(failed(code)),
        Err(miss) => Err(missed(miss)),
    }
}

impl<A: Apis + UiaEventApi + Witnessed> Registrar<A> {
    /// Registers the desktop's events, the listener's, in NVDA's order
    /// (`UIAHandler/__init__.py` 547 to 593): the desktop's root fetched
    /// first, then the focus handler on the client, then the global group
    /// on that root. A focus handler registered after the group receives
    /// the second identity Windows Terminal raises focus from.
    /// Each handler's invocations go to the sink `sink`
    /// makes for the kind it hears. A failure removes what it added.
    ///
    /// # Errors
    ///
    /// The first call that failed.
    pub fn desktop(&mut self, api: &mut A, mut sink: impl FnMut(EventKind) -> A::Sink) -> Call<()> {
        let focus_cache = focus_cache();
        let focus_request = made(api.cache_request(&focus_cache))?;
        let root = made(api.root_element(&focus_request))?;
        let focus = made(api.add_focus_handler(&focus_request, sink(EventKind::UiaFocus)))?;
        let parts = desktop_parts();
        let built = Self::group(api, Desktop, &parts, &mut sink);
        let registered = built.and_then(|(group, handlers)| {
            made(api.add_event_handler_group(&root, &group))?;
            Ok((group, handlers))
        });
        match registered {
            Ok((group, handlers)) => {
                let desktop = Made {
                    on: root,
                    group,
                    route: Desktop.route(),
                    handlers,
                };
                self.desktop.push((desktop, focus));
                Ok(())
            }
            Err(error) => {
                self.remove_focus(api, focus);
                Err(error)
            }
        }
    }

    /// Registers a follow's events on its focus and then on the parent,
    /// stopping at the first that fails, whose failure answers it; those
    /// made before stay, ended with the follow by its number. Each is found
    /// again here ([`Self::own`]). Each handler's invocations go to
    /// the sink `sink` makes for its element's follow and the kind it
    /// hears.
    pub fn follow(
        &mut self,
        api: &mut A,
        following: Following,
        mut sink: impl FnMut(Follow, EventKind) -> A::Sink,
    ) -> FollowRegistered {
        let Following {
            number,
            followed,
            group,
            trace: _,
        } = following;
        let parts = follow_parts(group);
        let mut answer = Ok(());
        let elements = followed.map(|Followed { focus, parent }| [Some(focus), parent]);
        for followed in elements.into_iter().flatten().flatten() {
            let of = Follow(number, followed.window);
            let before = self.follows.get(&number).and_then(|made| made.last());
            let registered =
                Self::own(api, &followed.key, before.map(|made| &made.on)).and_then(|element| {
                    let (group, handlers) =
                        Self::group(api, of, &parts, &mut |kind| sink(of, kind))?;
                    made(api.add_event_handler_group(&element, &group))?;
                    Ok(Made {
                        on: element,
                        group,
                        route: of.route(),
                        handlers,
                    })
                });
            match registered {
                Ok(follow) => self.follows.entry(number).or_default().push(follow),
                Err(error) => {
                    answer = Err(error);
                    break;
                }
            }
        }
        FollowRegistered {
            number,
            made: answer,
        }
    }

    /// This thread's own element of `key`: the focused element, or the parent
    /// of the one followed `before` it. One a worker found is never registered
    /// on, since it may answer on the worker's thread alone
    /// (`verbatim_uia::InMta`). One with another key is another element, and
    /// is not followed, as NVDA registers nothing on an element
    /// that has lost the focus (`UIAHandler/__init__.py` 701 to 712).
    fn own(api: &mut A, key: &ElementKey, before: Option<&A::Element>) -> Call<A::Element> {
        let request = made(api.cache_request(&Vec::new()))?;
        let found = match before {
            None => made(api.focused(&request))?,
            Some(before) => {
                let walker = made(api.raw_view_walker())?;
                made(api.walk(&walker, before, &TreeStep::Parent, &request))?
                    .ok_or(CallError::Gone(GoneBy::Check))?
            }
        };
        let is = made(api.runtime_id(&found))?;
        if ElementKey::of(RuntimeId(is)).as_ref() == Some(key) {
            Ok(found)
        } else {
            log::debug!(
                Category::Uia,
                "the focused element, or its parent, is not the one followed; it is not registered"
            );
            Err(CallError::Gone(GoneBy::Check))
        }
    }

    /// Removes the follow `number`'s registrations, each tried once; one
    /// whose removal failed is kept live until the thread ends.
    pub fn unfollow(&mut self, api: &mut A, number: RequestNumber) {
        for made in self.follows.remove(&number).unwrap_or_default() {
            self.remove(api, made);
        }
    }

    /// Ends every registration, as the thread's end does once the reader's
    /// workers have ended, then removes every handler of the client's, which
    /// takes what a failed removal left live.
    pub fn end(mut self, api: &mut A) {
        for (made, focus) in std::mem::take(&mut self.desktop) {
            self.remove(api, made);
            self.remove_focus(api, focus);
        }
        for made in std::mem::take(&mut self.follows).into_values().flatten() {
            self.remove(api, made);
        }
        let removed = made(api.remove_all_event_handlers());
        let (unremoved, unremoved_focus) = (self.unremoved.len(), self.unremoved_focus.len());
        if let Err(error) = removed {
            log::handled!(
                Category::Uia,
                ?error,
                unremoved,
                unremoved_focus,
                "RemoveAllEventHandlers failed as the registration thread ends"
            );
        } else {
            log::debug!(
                Category::Uia,
                unremoved,
                unremoved_focus,
                "the registration thread ends: RemoveAllEventHandlers"
            );
        }
    }

    /// Builds the group of `parts` for `of`: each part's handler with its
    /// own cache request, those asking the same ids sharing one. Local.
    fn group<O: Of>(
        api: &mut A,
        of: O,
        parts: &[Part],
        sink: &mut impl FnMut(EventKind) -> A::Sink,
    ) -> Call<(A::Group, Handlers<A>)> {
        let mut requests: BTreeMap<&[UiaPropertyId], A::Request> = BTreeMap::new();
        let group = made(api.create_event_handler_group())?;
        let mut handlers = Vec::new();
        for part in parts {
            let request = match requests.entry(&part.cache) {
                Entry::Occupied(shared) => shared.into_mut(),
                Entry::Vacant(new) => new.insert(made(api.cache_request(&part.cache))?),
            };
            let handler =
                made(api.add_handler(&group, &part.handled, request, of.route(), sink(part.kind)))?;
            handlers.push((part.kind, handler));
        }
        Ok((group, handlers))
    }

    /// Removes `made`'s group from its element; one whose removal failed
    /// stays live, kept until the thread ends.
    fn remove(&mut self, api: &mut A, made_on: Made<A>) {
        let removed = made(api.remove_event_handler_group(&made_on.on, &made_on.group));
        if let Err(error) = removed {
            log::handled!(
                Category::Uia,
                ?error,
                "RemoveEventHandlerGroup failed; the group stays live"
            );
            self.unremoved.push(made_on);
        }
    }

    /// Removes the focus handler `focus`; one whose removal failed stays
    /// live, which `RemoveAllEventHandlers` takes at the thread's end.
    fn remove_focus(&mut self, api: &mut A, focus: A::Focus) {
        if let Err(error) = made(api.remove_focus_handler(&focus)) {
            log::handled!(
                Category::Uia,
                ?error,
                "RemoveFocusChangedEventHandler failed; the handler stays live"
            );
            self.unremoved_focus.push(focus);
        }
    }
}

mod serving;
pub use serving::{Asked, AskedOf, Registers, Serving};

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "registration/routing_tests.rs"]
mod routing_tests;
