//! The event sinks' one body each, which the live callbacks and the
//! replay's both run: a UI Automation handler's ([`uia`]) and a hook's
//! ([`win_event`]), which judges the event by the refusals the hook's thread holds
//! ([`Refusing`]). Each builds what was heard under its event's trace and
//! hands it to the root. What a side gives is where a callback reads and
//! where it hands what it heard ([`Callbacks`]). What builds an event is
//! private to this crate, so neither side can write a sink of its own.

use std::cell::RefCell;
use std::num::NonZeroU64;

use verbatim_log::{self as log, SpanKind};
use verbatim_protocol::peer::EventKind;
use verbatim_windows_calls::api::{
    ClockApi, MsaaCallback, Refusal, UiaCallback, WindowsApi, Witnessed,
};

use crate::heard::{EventTraces, Listened};
use crate::registration::{self, Of};
use crate::win_event::{HookRefusals, hooked_tell};
use verbatim_reading::platform::CallbackApis;

/// Where a reader's callbacks read and hand what they heard, `D`. An API
/// whose calls no line of a recording holds, as `verbatim_win32::system::System`,
/// does not compile here.
pub trait Callbacks<D> {
    /// What a callback reads through.
    type Api: Witnessed;

    /// The traces its events begin.
    fn traces(&self) -> &EventTraces;

    /// Runs `read` over a callback's reads.
    ///
    /// # Errors
    ///
    /// Why they cannot be had, a defect it logged, whose event is dropped.
    fn reading<T>(&self, read: impl FnOnce(&mut Self::Api) -> T) -> Result<T, Refusal>;

    /// Hands `heard` to the root.
    fn hand(&self, heard: D);
}

/// Where a hook's callbacks read and hand what they heard.
pub trait HookCallbacks<D>: Callbacks<D> {
    /// Notes that `callback` came, before anything is read for it, and gives
    /// what says so once told whether it is kept: the live log's one line of
    /// each event, which nothing reads back.
    fn received(&self, callback: MsaaCallback) -> impl FnOnce(bool);
}

/// The refusals the listener's hooks judge by: the hook thread's own, which every sink
/// of its hooks judges by and which nothing else reads. Each side has one, so what a
/// sink judges by is what the root was told is in use.
#[derive(Debug)]
pub struct Refusing(RefCell<HookRefusals>);

impl Refusing {
    /// A thread's that judges by `refusals` from its hooks' first event on.
    #[must_use]
    pub const fn new(refusals: HookRefusals) -> Self {
        Self(RefCell::new(refusals))
    }

    /// Judges by `refusals`, which the root sent, from the next callback on: it is
    /// called between two. Gives what the thread is to hand the root, which stands
    /// behind every event judged before it.
    #[must_use = "the root waits for it"]
    pub fn take<E>(&self, refusals: HookRefusals) -> Listened<E> {
        let taken = Listened::RefusalsTaken(refusals.generation());
        self.0.replace(refusals);
        taken
    }
}

/// An invocation of a handler of `of`'s that hears events of `kind`, its
/// event numbered `number`.
///
/// # Errors
///
/// Why it was dropped with nothing read.
pub fn uia<O: Of, A: CallbackApis + Witnessed>(
    callbacks: &impl Callbacks<O::Delivered<A::Element>, Api = A>,
    (of, kind): (O, EventKind),
    callback: UiaCallback<A::Element>,
    number: NonZeroU64,
) -> Result<(), Refusal> {
    let trace = callbacks.traces().of(number);
    log::under(SpanKind::Event, trace, || {
        let heard = |api: &mut _| registration::heard(api, of, kind, callback, trace);
        if let Some(heard) = callbacks.reading(heard)? {
            callbacks.hand(heard);
        }
        Ok(())
    })
}

/// A `WinEvent` one of the listener's hooks heard, its event numbered
/// `number`, dropped where `refusing` refuses it.
///
/// # Errors
///
/// Why it was dropped with nothing read.
pub fn win_event<E, C>(
    callbacks: &C,
    refusing: &Refusing,
    callback: MsaaCallback,
    number: NonZeroU64,
) -> Result<(), Refusal>
where
    C: HookCallbacks<Listened<E>, Api: WindowsApi + ClockApi>,
{
    let trace = callbacks.traces().of(number);
    log::under(SpanKind::Event, trace, || {
        let received = callbacks.received(callback);
        let tell = {
            let refusals = refusing.0.borrow();
            callbacks.reading(|api| hooked_tell(api, callback, trace, &refusals))
        };
        received(matches!(tell, Ok(Some(_))));
        if let Some(tell) = tell? {
            callbacks.hand(Listened::WinEvent(tell));
        }
        Ok(())
    })
}
