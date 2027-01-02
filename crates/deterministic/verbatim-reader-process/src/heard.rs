//! What a reader's callbacks hand its root, and the traces they begin.

use std::num::NonZeroU64;
use std::sync::Arc;

use verbatim_model::{Origin, TraceId};
use verbatim_protocol::peer::WinEventTell;
use verbatim_rule_types::RulesGeneration;
use verbatim_windows_calls::api::EventNumbers;

use crate::win_event::DesktopHook;
use verbatim_reading::event::{DesktopSaid, Heard};

/// The traces a reader's events begin: `origin`'s, each numbered as its
/// callback is entered from the reader's one count ([`EventNumbers`]),
/// which its live sinks share and its `delivered` lines hold.
#[derive(Debug)]
pub struct EventTraces {
    origin: Origin,
    numbers: Arc<EventNumbers>,
}

impl EventTraces {
    /// The traces of `origin`'s events, none begun yet.
    #[must_use]
    pub fn new(origin: Origin) -> Self {
        Self {
            origin,
            numbers: Arc::default(),
        }
    }

    /// The count its events are numbered from, which its sinks take.
    #[must_use]
    pub fn numbers(&self) -> Arc<EventNumbers> {
        Arc::clone(&self.numbers)
    }

    /// The trace of the event numbered `number`.
    #[must_use]
    pub const fn of(&self, number: NonZeroU64) -> TraceId {
        TraceId::new(self.origin, number)
    }
}

/// What the listener's callbacks and its hook thread hand its root.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(deserialize = "E: verbatim_reading::saved::Element"))]
pub enum Listened<E> {
    /// A UI Automation event.
    Uia(Heard<E, DesktopSaid>),
    /// A `WinEvent` that the hook kept and no rule refused.
    WinEvent(WinEventTell),
    /// The desktop's hooks the root asked for are set
    /// ([`crate::role::ListenerAsks::SetHooks`]): ahead of every event of
    /// theirs, since the hook thread hears none until it has set them all.
    HooksSet(Vec<DesktopHook>),
    /// The hook thread judges by the refusals of this generation
    /// ([`crate::role::ListenerAsks::ChangeRefusals`]): behind every event it judged by
    /// older ones, and ahead of every one it judges by these.
    RefusalsTaken(RulesGeneration),
}

#[cfg(test)]
mod tests {
    /// Each event of a reader's begins a trace of its own, numbered from 1 over
    /// all its handlers, each of which takes the reader's count.
    #[test]
    fn each_event_begins_a_trace_of_its_readers() {
        let trace = verbatim_protocol::peer::fixtures::TRACE;
        let traces = super::EventTraces::new(trace.origin());
        assert_eq!(traces.of(traces.numbers().next()), trace);
        let second = traces.of(traces.numbers().next());
        assert_eq!(second.to_string(), "listener-1.1:2");
    }
}
