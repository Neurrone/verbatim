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
use verbatim_protocol::peer::window::TellWindow;
use verbatim_protocol::peer::{DesktopKind, EventKind, FollowedKind, RequestNumber};

use verbatim_protocol::peer::tell::event_source::{desktop, follow};
use verbatim_windows_calls::api::{Handled, Missed, Route, UiaCallback, UiaEventApi, Witnessed};

use crate::heard::Listened;
use crate::role::FollowRegistered;
use verbatim_reading::answers::{self, Api};
use verbatim_reading::event::{Arrived, DesktopHears, FollowSaid, Heard, HeardKind, uia_cache};
use verbatim_reading::platform::{Apis, Call, CallError, CallErrorExt as _, CallbackApis, GoneBy};
use verbatim_reading::run::Followed;
use verbatim_reading::saved::{Saved, Unrestorable, Unsaved};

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
#[serde(bound(deserialize = "E: verbatim_reading::saved::Element"))]
pub struct FollowHeard<E> {
    /// The follow's request.
    pub number: RequestNumber,
    /// The facts of the followed element's nearest window.
    pub window: TellWindow,
    /// The event.
    pub heard: Heard<E, FollowSaid>,
}

/// Whom a registration's events are about, which names what its handlers hear
/// and what its callbacks hand the root.
/// Its recorded form is its [`Route`], and one of another kind does not restore.
pub trait Of: Copy {
    /// What a handler of its hears.
    type Hears: HeardKind;

    /// What a callback hands the root, of elements `E`.
    type Delivered<E>;

    /// The registration a handler of `kind` is of and what it hears, for a restored
    /// handler's sink; none for a kind no registration of this kind has.
    fn routed(kind: RegisteredKind) -> Option<(Self, Self::Hears)>;

    /// Builds what was heard of `arrived`, an event that began `trace`, on the callback's thread, with no
    /// call into the application: the sender's properties come from the
    /// event's cache, and a follow's window is the one its registration was
    /// given, whose facts are window functions'. `None` for one that is not heard.
    fn heard<P: CallbackApis + Witnessed>(
        self,
        api: &mut P,
        arrived: Arrived<P::Element, Self::Hears>,
        trace: TraceId,
    ) -> Option<Self::Delivered<P::Element>>;
}

/// The desktop's registration, the listener's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(into = "Route", try_from = "Route")]
pub struct Desktop;

impl From<Desktop> for Route {
    fn from(Desktop: Desktop) -> Self {
        Self::Desktop
    }
}

impl TryFrom<Route> for Desktop {
    type Error = &'static str;

    fn try_from(route: Route) -> Result<Self, &'static str> {
        match route {
            Route::Desktop => Ok(Self),
            Route::Follow { .. } => Err("a follow's route is not the desktop's"),
        }
    }
}

impl Of for Desktop {
    type Hears = DesktopHears;
    type Delivered<E> = Listened<E>;

    fn routed(kind: RegisteredKind) -> Option<(Self, DesktopHears)> {
        match kind {
            RegisteredKind::Desktop(hears) => Some((Self, hears)),
            RegisteredKind::Followed(..) => None,
        }
    }

    fn heard<P: CallbackApis + Witnessed>(
        self,
        api: &mut P,
        arrived: Arrived<P::Element, DesktopHears>,
        trace: TraceId,
    ) -> Option<Listened<P::Element>> {
        arrived.heard(api, trace).map(Listened::Uia)
    }
}

/// An outpost's follow, by its request, of an element in this nearest
/// window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(into = "Route", try_from = "Route")]
pub struct Follow(pub RequestNumber, pub WindowHandle);

impl From<Follow> for Route {
    fn from(Follow(number, window): Follow) -> Self {
        Self::Follow {
            number: number.0.get(),
            window: isize::from(window),
        }
    }
}

impl TryFrom<Route> for Follow {
    type Error = &'static str;

    fn try_from(route: Route) -> Result<Self, &'static str> {
        let Route::Follow { number, window } = route else {
            return Err("the desktop's route is no follow's");
        };
        let number = NonZeroU64::new(number).map(RequestNumber);
        let window = WindowHandle::try_from(u64::from_ne_bytes(window.to_ne_bytes())).ok();
        number
            .zip(window)
            .map(|(number, window)| Self(number, window))
            .ok_or("a follow's route names no request or no window")
    }
}

impl Of for Follow {
    type Hears = FollowedKind;
    type Delivered<E> = FollowHeard<E>;

    fn routed(kind: RegisteredKind) -> Option<(Self, FollowedKind)> {
        match kind {
            RegisteredKind::Followed(follow, kind) => Some((follow, kind)),
            RegisteredKind::Desktop(_) => None,
        }
    }

    fn heard<P: CallbackApis + Witnessed>(
        self,
        api: &mut P,
        arrived: Arrived<P::Element, FollowedKind>,
        trace: TraceId,
    ) -> Option<FollowHeard<P::Element>> {
        let Self(number, window) = self;
        let (facts, heard) = arrived.heard_in(api, window, trace)?;
        Some(FollowHeard {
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
    kind: O::Hears,
    callback: UiaCallback<P::Element>,
    trace: TraceId,
) -> Option<O::Delivered<P::Element>> {
    of.heard(api, Arrived::of(kind, callback)?, trace)
}

/// One handler of the plan: the events it hears, what it is added for, and
/// the ids its events' senders are cached with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part<K> {
    /// The kind of event it hears.
    pub kind: K,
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

/// The ids the desktop's focus handler caches the focus with.
#[must_use]
pub(crate) fn focus_cache() -> Vec<UiaPropertyId> {
    cache(EventKind::UiaFocus)
}

/// Each of `heard` as a handler of the plan, with what its kind's events are
/// cached with.
fn parts<K: Copy + Into<EventKind>>(heard: Vec<(K, Handled)>) -> Vec<Part<K>> {
    let parts = heard.into_iter().map(|(kind, handled)| Part {
        kind,
        handled,
        cache: cache(kind.into()),
    });
    parts.collect()
}

/// The handlers of the desktop's group, the listener's ([`desktop`]).
#[must_use]
pub fn desktop_parts() -> Vec<Part<DesktopKind>> {
    parts(desktop())
}

/// The handlers of a follow's group on an element, by the follow's group
/// ([`follow`]).
#[must_use]
pub(crate) fn follow_parts(group: FollowGroup) -> Vec<Part<FollowedKind>> {
    parts(follow(group))
}

/// What the elements of the registration `O` were given to hear events of kinds `K`,
/// kept until it is removed.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "A::Element: serde::Serialize, A::Group: serde::Serialize, \
                 A::Handler: serde::Serialize, O: serde::Serialize, K: serde::Serialize",
    deserialize = "A::Element: serde::de::DeserializeOwned, A::Group: serde::de::DeserializeOwned, \
                   A::Handler: serde::de::DeserializeOwned, O: serde::de::DeserializeOwned, \
                   K: serde::de::DeserializeOwned"
))]
struct Made<A: UiaEventApi, O, K> {
    /// The element its group is registered on.
    on: A::Element,
    group: A::Group,
    /// Whose its handlers' invocations are, recorded as its route.
    #[serde(rename = "route")]
    of: O,
    /// The group's handlers, each with the kind it hears, held for their
    /// lives' end with the group.
    handlers: Handlers<A, K>,
}

/// A group's handlers, each with the kind it hears.
type Handlers<A, K> = Vec<(K, <A as UiaEventApi>::Handler)>;

/// What a live handler hears, by whose registration it is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisteredKind {
    /// The desktop's.
    Desktop(DesktopHears),
    /// This follow's.
    Followed(Follow, FollowedKind),
}

/// A live handler of a registration, as the registration part holds it:
/// its kind, with whose it is, and its element's and handler's recording ids,
/// from which a replay's restore seeds the handlers it hears by.
#[derive(Debug)]
pub struct Registration<'a, A: UiaEventApi> {
    /// The kind it hears.
    pub kind: RegisteredKind,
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
    desktop: Vec<(Made<A, Desktop, DesktopKind>, A::Focus)>,
    #[serde(with = "verbatim_reading::saved::pairs")]
    follows: BTreeMap<RequestNumber, Vec<Made<A, Follow, FollowedKind>>>,
    /// Follows' registrations whose removal failed, still live on the client. The
    /// desktop's is removed only as the thread ends.
    unremoved: Vec<Made<A, Follow, FollowedKind>>,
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
        let desktop = self.desktop.iter().flat_map(|(made, _)| {
            made.registrations(|Desktop, kind| RegisteredKind::Desktop(DesktopHears::Uia(kind)))
        });
        let follows = self.follows.values().flatten().chain(&self.unremoved);
        let follows = follows.flat_map(|made| made.registrations(RegisteredKind::Followed));
        let desktop_focus = self.desktop.iter().map(|(_, focus)| focus);
        let focus = desktop_focus.chain(&self.unremoved_focus);
        let focus = focus.map(|focus| Registration {
            kind: RegisteredKind::Desktop(DesktopHears::Focus),
            handler: Handler::Focus(focus),
        });
        desktop.chain(follows).chain(focus).collect()
    }
}

impl<A: UiaEventApi, O: Copy, K: Copy> Made<A, O, K> {
    /// Its handlers, each of which hears what `kind` makes of its kind.
    fn registrations(
        &self,
        kind: impl Fn(O, K) -> RegisteredKind,
    ) -> impl Iterator<Item = Registration<'_, A>> {
        self.handlers
            .iter()
            .map(move |(each, handler)| Registration {
                kind: kind(self.of, *each),
                handler: Handler::Group {
                    on: &self.on,
                    handler,
                },
            })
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
        verbatim_reading::saved::saving(|serializer| serde::Serialize::serialize(self, serializer))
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
        verbatim_reading::saved::restore_part(part, |deserializer| {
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
    pub fn desktop(
        &mut self,
        api: &mut A,
        mut sink: impl FnMut(DesktopHears) -> A::Sink,
    ) -> Call<()> {
        let focus_cache = focus_cache();
        let focus_request = made(api.cache_request(&focus_cache))?;
        let root = made(api.root_element(&focus_request))?;
        let focus = made(api.add_focus_handler(&focus_request, sink(DesktopHears::Focus)))?;
        let parts = desktop_parts();
        let built = Self::group(api, Desktop.into(), &parts, |kind| {
            sink(DesktopHears::Uia(kind))
        });
        let registered = built.and_then(|(group, handlers)| {
            made(api.add_event_handler_group(&root, &group))?;
            Ok((group, handlers))
        });
        match registered {
            Ok((group, handlers)) => {
                let desktop = Made {
                    on: root,
                    group,
                    of: Desktop,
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
        mut sink: impl FnMut(Follow, FollowedKind) -> A::Sink,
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
                        Self::group(api, of.into(), &parts, |kind| sink(of, kind))?;
                    made(api.add_event_handler_group(&element, &group))?;
                    Ok(Made {
                        on: element,
                        group,
                        of,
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
            self.unremoved.extend(Self::remove(api, made));
        }
    }

    /// Ends every registration, as the thread's end does once the reader's
    /// workers have ended, then removes every handler of the client's, which
    /// takes what a failed removal left live.
    pub fn end(mut self, api: &mut A) {
        let mut desktop = Vec::new();
        for (made, focus) in std::mem::take(&mut self.desktop) {
            desktop.extend(Self::remove(api, made));
            self.remove_focus(api, focus);
        }
        for made in std::mem::take(&mut self.follows).into_values().flatten() {
            self.unremoved.extend(Self::remove(api, made));
        }
        let removed = made(api.remove_all_event_handlers());
        let unremoved = desktop.len().saturating_add(self.unremoved.len());
        let unremoved_focus = self.unremoved_focus.len();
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

    /// Builds the group of `parts`, whose invocations go to `route`: each part's handler with its
    /// own cache request, those asking the same ids sharing one. Local.
    fn group<K: Copy>(
        api: &mut A,
        route: Route,
        parts: &[Part<K>],
        mut sink: impl FnMut(K) -> A::Sink,
    ) -> Call<(A::Group, Handlers<A, K>)> {
        let mut requests: BTreeMap<&[UiaPropertyId], A::Request> = BTreeMap::new();
        let group = made(api.create_event_handler_group())?;
        let mut handlers = Vec::new();
        for part in parts {
            let request = match requests.entry(&part.cache) {
                Entry::Occupied(shared) => shared.into_mut(),
                Entry::Vacant(new) => new.insert(made(api.cache_request(&part.cache))?),
            };
            let handler =
                made(api.add_handler(&group, &part.handled, request, route, sink(part.kind)))?;
            handlers.push((part.kind, handler));
        }
        Ok((group, handlers))
    }

    /// Removes `made`'s group from its element, and gives back one whose
    /// removal failed, which stays live and is kept until the thread ends.
    fn remove<O, K>(api: &mut A, made_on: Made<A, O, K>) -> Option<Made<A, O, K>> {
        let removed = made(api.remove_event_handler_group(&made_on.on, &made_on.group));
        let error = removed.err()?;
        log::handled!(
            Category::Uia,
            ?error,
            "RemoveEventHandlerGroup failed; the group stays live"
        );
        Some(made_on)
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
