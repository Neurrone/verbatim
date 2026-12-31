//! The sinks a registration takes, where its callbacks go, each numbered
//! from its reader's one count as the platform enters it
//! ([`EventNumbers`]; the parent module's docs).

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{MsaaCallback, UiaCallback};
use crate::api::outside::act;
use crate::api::{OutsideCall, Refusal, Writes};
use crate::object::ObjectId;

/// The numbers a reader's events are given: one count for every callback
/// of the reader's, since Windows chooses the thread that delivers an
/// event, each drawn as the platform enters a callback. A dropped event
/// leaves a gap in the numbers.
#[derive(Debug, Default)]
pub struct EventNumbers(AtomicU64);

impl EventNumbers {
    /// The next event's number.
    pub fn next(&self) -> NonZeroU64 {
        // Only that each number is given once matters, so no order is kept:
        // the `delivered` line holds the one taken.
        let last = self.0.fetch_add(1, Ordering::Relaxed);
        NonZeroU64::MIN.saturating_add(last)
    }
}

/// Where a UI Automation handler's invocations go, on UI Automation's
/// threads, each with its sender an object of `E`'s and its event's number.
pub struct UiaSink<E> {
    /// The count its events are numbered from.
    numbers: Arc<EventNumbers>,
    /// Where each numbered invocation goes.
    deliver: Arc<dyn Fn(UiaCallback<E>, NonZeroU64) -> Result<(), Refusal> + Send + Sync>,
    /// Where the platform's reading of an event's value is written; none for a
    /// sink no recorder wraps.
    recorder: Option<&'static dyn Writes>,
}

impl<E> UiaSink<E> {
    /// A sink that hands each invocation to `deliver`, numbered from
    /// `numbers`.
    pub fn new(
        numbers: Arc<EventNumbers>,
        deliver: impl Fn(UiaCallback<E>, NonZeroU64) -> Result<(), Refusal> + Send + Sync + 'static,
    ) -> Self {
        Self {
            numbers,
            deliver: Arc::new(deliver),
            recorder: None,
        }
    }

    /// The sink, whose [`UiaSink::reading`] is written to `recorder`.
    pub(super) fn recorded(self, recorder: &'static dyn Writes) -> Self {
        Self {
            recorder: Some(recorder),
            ..self
        }
    }

    /// Reads the value of an event about to be delivered, by `read`: the
    /// platform's, before the event has a line.
    pub fn reading<T>(&self, read: impl FnOnce() -> T) -> T {
        match self.recorder {
            Some(recorder) => act(recorder, OutsideCall::EventValue, read),
            None => read(),
        }
    }

    /// Delivers `callback` into it, its event numbered now: the platform's
    /// entry.
    pub fn deliver(&self, callback: UiaCallback<E>) {
        // A wrapping sink wrote what became of it; the platform hears nothing.
        let _ = self.numbered(callback, self.numbers.next());
    }

    /// Delivers `callback`, its event numbered `number` already: a wrapping
    /// sink's entry.
    ///
    /// # Errors
    ///
    /// Why the event was dropped with nothing read.
    pub fn numbered(&self, callback: UiaCallback<E>, number: NonZeroU64) -> Result<(), Refusal> {
        (self.deliver)(callback, number)
    }

    /// The count its events are numbered from, which a sink wrapping it
    /// numbers from too.
    #[must_use]
    pub fn numbers(&self) -> Arc<EventNumbers> {
        Arc::clone(&self.numbers)
    }
}

impl<E> Clone for UiaSink<E> {
    fn clone(&self) -> Self {
        Self {
            numbers: Arc::clone(&self.numbers),
            deliver: Arc::clone(&self.deliver),
            recorder: self.recorder,
        }
    }
}

impl<E> std::fmt::Debug for UiaSink<E> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("UiaSink")
    }
}

/// Where a replayed UI Automation handler's invocations go: the replay's
/// one thread, so its sink need not cross threads. Each is delivered with
/// the number its `delivered` line holds.
pub struct ReplayedSink(Box<dyn Fn(UiaCallback<ObjectId>, NonZeroU64) -> Result<(), Refusal>>);

impl ReplayedSink {
    /// A sink that hands each invocation to `deliver`.
    pub fn new(
        deliver: impl Fn(UiaCallback<ObjectId>, NonZeroU64) -> Result<(), Refusal> + 'static,
    ) -> Self {
        Self(Box::new(deliver))
    }

    /// Delivers `callback`, its event numbered `number`.
    pub fn deliver(&self, callback: UiaCallback<ObjectId>, number: NonZeroU64) {
        // The replay's own callbacks drop where the line says, and nothing is
        // written of it.
        let _ = (self.0)(callback, number);
    }
}

impl std::fmt::Debug for ReplayedSink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ReplayedSink")
    }
}

/// Where a hook's `WinEvent`s go, on the thread that set the hook, each
/// with its event's number.
pub struct WinEventSink {
    /// The count its events are numbered from.
    numbers: Arc<EventNumbers>,
    /// Where each numbered callback goes.
    deliver: Box<dyn Fn(MsaaCallback, NonZeroU64) -> Result<(), Refusal>>,
}

impl WinEventSink {
    /// A sink that hands each callback to `deliver`, numbered from
    /// `numbers`.
    pub fn new(
        numbers: Arc<EventNumbers>,
        deliver: impl Fn(MsaaCallback, NonZeroU64) -> Result<(), Refusal> + 'static,
    ) -> Self {
        Self {
            numbers,
            deliver: Box::new(deliver),
        }
    }

    /// Delivers `callback` into it, its event numbered now: the platform's
    /// entry.
    pub fn deliver(&self, callback: MsaaCallback) {
        // A wrapping sink wrote what became of it; the platform hears nothing.
        let _ = self.numbered(callback, self.numbers.next());
    }

    /// Delivers `callback`, its event numbered `number` already: a wrapping
    /// sink's entry, and the replay's, with the number its line holds.
    ///
    /// # Errors
    ///
    /// Why the event was dropped with nothing read.
    pub fn numbered(&self, callback: MsaaCallback, number: NonZeroU64) -> Result<(), Refusal> {
        (self.deliver)(callback, number)
    }

    /// The count its events are numbered from, which a sink wrapping it
    /// numbers from too.
    #[must_use]
    pub fn numbers(&self) -> Arc<EventNumbers> {
        Arc::clone(&self.numbers)
    }
}

impl std::fmt::Debug for WinEventSink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("WinEventSink")
    }
}
