//! The event sinks' one body each, which the live callbacks and the
//! replay's both run: a UI Automation handler's ([`uia`]) and a hook's
//! ([`win_event`]). Each builds what was heard under its event's trace and
//! hands it to the root. What a side gives is where a callback reads and
//! where it hands what it heard ([`Callbacks`]). What builds an event is
//! private to this crate, so neither side can write a sink of its own:
//!
//! ```compile_fail,E0603
//! use verbatim_reader_rules_rewrite::registration::heard;
//! ```
//!
//! ```compile_fail,E0603
//! use verbatim_reader_rules_rewrite::win_event::hooked_tell;
//! ```

use std::num::NonZeroU64;

use verbatim_log::{self as log, SpanKind};
use verbatim_protocol::peer::EventKind;
use verbatim_windows_calls::api::{
    ClockApi, Heard, MsaaCallback, Refusal, UiaCallback, WindowsApi, Witnessed,
};

use crate::event::{EventTraces, Listened};
use crate::platform::CallbackApis;
use crate::registration::{self, Of};
use crate::win_event::hooked_tell;

/// Where a reader's callbacks read and hand what they heard, `D`. An API
/// whose calls no line of a recording holds, as `verbatim_live::System`,
/// does not compile here:
///
/// ```compile_fail,E0277
/// use verbatim_reader_rules_rewrite::callbacks::Callbacks;
/// use verbatim_reader_rules_rewrite::event::EventTraces;
/// use verbatim_windows_calls::api::Refusal;
/// struct System;
/// struct Raw(EventTraces);
/// impl<D> Callbacks<D> for Raw {
///     type Api = System;
///     fn traces(&self) -> &EventTraces {
///         &self.0
///     }
///     fn reading<T>(&self, read: impl FnOnce(&mut System) -> T) -> Result<T, Refusal> {
///         Ok(read(&mut System))
///     }
///     fn hand(&self, _: D) {}
/// }
/// ```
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

/// An invocation of a handler of `of`'s that hears events of `kind`, its
/// event numbered `number`, and whether it was read.
pub fn uia<O: Of, A: CallbackApis + Witnessed>(
    callbacks: &impl Callbacks<O::Delivered<A::Element>, Api = A>,
    (of, kind): (O, EventKind),
    callback: UiaCallback<A::Element>,
    number: NonZeroU64,
) -> Heard {
    let trace = callbacks.traces().of(number);
    log::under(SpanKind::Event, trace, || {
        match callbacks.reading(|api| registration::heard(api, of, kind, callback, trace)) {
            Ok(heard) => {
                if let Some(heard) = heard {
                    callbacks.hand(heard);
                }
                Heard::Read
            }
            Err(why) => Heard::Dropped(why),
        }
    })
}

/// A `WinEvent` one of the listener's hooks heard, its event numbered
/// `number`, and whether it was read.
pub fn win_event<E, C>(callbacks: &C, callback: MsaaCallback, number: NonZeroU64) -> Heard
where
    C: HookCallbacks<Listened<E>, Api: WindowsApi + ClockApi>,
{
    let trace = callbacks.traces().of(number);
    log::under(SpanKind::Event, trace, || {
        let received = callbacks.received(callback);
        let tell = callbacks.reading(|api| hooked_tell(api, callback, trace));
        received(matches!(tell, Ok(Some(_))));
        match tell {
            Ok(tell) => {
                if let Some(tell) = tell {
                    callbacks.hand(Listened::WinEvent(tell));
                }
                Heard::Read
            }
            Err(why) => Heard::Dropped(why),
        }
    })
}
