//! The registration thread's turn, the one body the live thread and the
//! replay both run: what it does with each thing its root asks of it
//! ([`Serving::take`]), and what it tells the root. Each side makes the
//! handlers' sinks and says how a panic is caught ([`Catch`]); the rules
//! are here alone, [`Registers`] is sealed and what is asked is opaque, so
//! neither side can write its own (Dickson, 2026-12-21).
//!
//! A panic in an item tells the root `Item::RegistrationPanicked`, which
//! ends the reader; from then on only releases are made, since the
//! registrations are not trusted after the unwind
//! (`books/dev/src/explanation/design/containment.md`, "A panic in a reader").

use std::convert::Infallible;
use std::fmt::Debug;

use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::TraceId;
use verbatim_protocol::peer::{EventKind, FromListener, FromOutpost, RequestNumber};
use verbatim_windows_calls::api::{UiaEventApi, Witnessed};

use super::{Desktop, Follow, Following, Of, Registrar};
use crate::job::Catch;
use crate::platform::{Apis, UnopenedElement};
use crate::role::{FollowRegistered, Hears, ListenerAnswer, ListenerAsks, OutpostAsks};
use crate::saved::{Saved, Unsaved};
use crate::shell::Item;
use crate::win_event::HookRefusals;

/// What the registration thread is asked, in order, of a reader whose
/// elements are `E` and whose registrations are `R`, as its root's `send`
/// writes it. Only [`Serving::take`] opens it, so no side has a rule of its
/// own.
#[derive(Debug, serde::Serialize)]
#[serde(transparent)]
pub struct Asked<E, R>(Ask<E, R>);

#[derive(Debug, serde::Serialize)]
enum Ask<E, R> {
    /// A registration the root asked for.
    Register(R),
    /// The removal of a follow's registrations.
    Unregister(RequestNumber),
    /// Elements no worker keeps, released here.
    Release(Vec<UnopenedElement<E>>),
}

/// What a root asks of its own process, by the part that does it.
#[derive(Debug)]
pub enum AskedOf<E: Debug, S: Registers<E>> {
    /// The registration thread.
    Registration(Asked<E, S::Registration>),
    /// A hook thread, to be started: set the desktop's hooks, which judge by these.
    Hooks(S::Refuses),
    /// The hook thread: judge by these from now on.
    Refusals(S::Refuses),
}

/// What a root asks its registration thread.
impl<E, R> verbatim_windows_calls::api::HandOff for Asked<E, R>
where
    Self: serde::Serialize,
{
    fn route(&self) -> verbatim_windows_calls::api::route::Route {
        verbatim_windows_calls::api::route::Route::RootToRegistration
    }
}

impl<E, R> Asked<E, R> {
    /// Make `registration`, and answer.
    pub const fn register(registration: R) -> Self {
        Self(Ask::Register(registration))
    }

    /// Remove the follow `number`'s registrations, with no answer.
    #[must_use]
    pub const fn unregister(number: RequestNumber) -> Self {
        Self(Ask::Unregister(number))
    }

    /// Release `elements`, which no worker keeps.
    #[must_use]
    pub const fn release(elements: Vec<UnopenedElement<E>>) -> Self {
        Self(Ask::Release(elements))
    }
}

mod sealed {
    use verbatim_protocol::peer::{FromListener, FromOutpost};

    pub trait Sealed {}
    impl Sealed for FromListener {}
    impl Sealed for FromOutpost {}
}

/// What a reader registers for events, by what its root writes Core.
pub trait Registers<E: Debug>: Hears<E> + sealed::Sealed {
    /// A registration its root asks for.
    type Registration: Debug;

    /// Whom its registrations' events are about.
    type Of: Of<Delivered<E> = Self::Delivered> + Send + Sync + 'static;

    /// What its `WinEvent` hooks refuse: what cannot be for an outpost, which sets
    /// none.
    type Refuses: Debug + Into<HookRefusals>;

    /// Which part of the process its root's `asks` ask.
    fn to_ask(asks: Self::Asks) -> AskedOf<E, Self>;

    /// The trace `registration` was asked for; `None` for the listener's,
    /// which its start asks.
    fn asked_for(registration: &Self::Registration) -> Option<TraceId>;

    /// Makes `registration` through `api`, each handler's invocations going
    /// to the sink `sink` makes of whom and what it hears, and gives its
    /// answer.
    fn register<A: Apis<Element = E> + UiaEventApi + Witnessed>(
        registrar: &mut Registrar<A>,
        api: &mut A,
        may_block: &A::MayBlock,
        registration: Self::Registration,
        sink: impl FnMut(Self::Of, EventKind) -> A::Sink,
    ) -> Self::Answer;
}

impl<E: Debug> Registers<E> for FromListener {
    /// The desktop's.
    type Registration = ();
    type Of = Desktop;
    type Refuses = HookRefusals;

    fn to_ask(asks: ListenerAsks) -> AskedOf<E, Self> {
        match asks {
            ListenerAsks::RegisterDesktop => AskedOf::Registration(Asked::register(())),
            ListenerAsks::SetHooks(refusals) => AskedOf::Hooks(refusals),
            ListenerAsks::ChangeRefusals(refusals) => AskedOf::Refusals(refusals),
        }
    }

    fn asked_for((): &()) -> Option<TraceId> {
        None
    }

    fn register<A: Apis<Element = E> + UiaEventApi + Witnessed>(
        registrar: &mut Registrar<A>,
        api: &mut A,
        _: &A::MayBlock,
        (): (),
        mut sink: impl FnMut(Desktop, EventKind) -> A::Sink,
    ) -> ListenerAnswer {
        ListenerAnswer::Registered(registrar.desktop(api, |kind| sink(Desktop, kind)))
    }
}

impl<E: Debug> Registers<E> for FromOutpost {
    type Registration = Following<E>;
    type Of = Follow;
    type Refuses = Infallible;

    fn to_ask(asks: OutpostAsks<E>) -> AskedOf<E, Self> {
        AskedOf::Registration(match asks {
            OutpostAsks::Register(following) => Asked::register(following),
            OutpostAsks::Unregister(number) => Asked::unregister(number),
        })
    }

    fn asked_for(following: &Following<E>) -> Option<TraceId> {
        Some(following.trace)
    }

    fn register<A: Apis<Element = E> + UiaEventApi + Witnessed>(
        registrar: &mut Registrar<A>,
        api: &mut A,
        may_block: &A::MayBlock,
        following: Following<E>,
        sink: impl FnMut(Follow, EventKind) -> A::Sink,
    ) -> FollowRegistered {
        registrar.follow(api, may_block, following, sink)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// It makes what it is asked.
    Running,
    /// An item of its unwound: it makes only releases.
    Unwound,
}

/// A reader's registrations as the registration thread serves them.
#[derive(Debug)]
pub struct Serving<A: UiaEventApi> {
    registrar: Registrar<A>,
    api: A,
    state: State,
}

impl<A: Apis + UiaEventApi + Witnessed> Serving<A> {
    /// `registrar`'s registrations, made through `api`: a new one's, before
    /// anything is asked, or a restored one's.
    #[must_use]
    pub const fn new(registrar: Registrar<A>, api: A) -> Self {
        Self {
            registrar,
            api,
            state: State::Running,
        }
    }

    /// Takes what the root asked, on the registration thread, each handler
    /// it adds given the sink `sink` makes, and gives what it tells the
    /// root, in the turn that took it.
    pub fn take<S: Registers<A::Element>>(
        &mut self,
        asked: Asked<A::Element, S::Registration>,
        may_block: &A::MayBlock,
        sink: impl FnMut(S::Of, EventKind) -> A::Sink,
        catch: impl Catch,
    ) -> Option<Item<A::Element, S>> {
        let asked = match (asked.0, self.state) {
            (asked, State::Running) => asked,
            (Ask::Release(elements), State::Unwound) => {
                release(elements, may_block);
                return None;
            }
            // Its elements stray to this thread's releases.
            (dropped @ (Ask::Register(_) | Ask::Unregister(_)), State::Unwound) => {
                log::handled!(
                    Category::Events,
                    "a registration asked after the registration thread panicked is dropped"
                );
                drop(dropped);
                return None;
            }
        };
        let Self { registrar, api, .. } = self;
        let made = catch.catch(|| match asked {
            Ask::Register(registration) => {
                log::under(SpanKind::Job, S::asked_for(&registration), || {
                    Some(S::register(registrar, api, may_block, registration, sink))
                })
            }
            Ask::Unregister(number) => {
                registrar.unfollow(api, number);
                None
            }
            Ask::Release(elements) => {
                release(elements, may_block);
                None
            }
        });
        let Ok(answer) = made else {
            self.state = State::Unwound;
            return Some(Item::RegistrationPanicked);
        };
        answer.map(Item::Answered)
    }

    /// Ends every registration, and gives the API back.
    ///
    /// # Errors
    ///
    /// An item unwound: its registrations are not trusted, so they are given
    /// back unclosed, to be kept until the process ends.
    pub fn end(mut self) -> Result<A, Box<Self>> {
        match self.state {
            State::Running => {
                self.registrar.end(&mut self.api);
                Ok(self.api)
            }
            State::Unwound => Err(Box::new(self)),
        }
    }
}

impl<A> Serving<A>
where
    A: UiaEventApi<
            Element: serde::Serialize,
            Group: serde::Serialize,
            Handler: serde::Serialize,
            Focus: serde::Serialize,
        >,
{
    /// The registration part, as [`Registrar::save`] makes it; none once an
    /// item of its unwound.
    ///
    /// # Errors
    ///
    /// As [`Registrar::save`].
    #[must_use]
    pub fn checkpoint(&self) -> Option<Result<Saved, Unsaved>> {
        match self.state {
            State::Running => Some(self.registrar.save()),
            State::Unwound => None,
        }
    }
}

/// Releases `elements` on this thread, which may block.
fn release<E>(elements: Vec<UnopenedElement<E>>, may_block: &impl crate::platform::Opens<E>) {
    for element in elements {
        drop(element.open(may_block));
    }
}
