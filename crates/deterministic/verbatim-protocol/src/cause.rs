//! What began a chain of Core's work, and when: its trace and its cause
//! (ADR 0011, "Logging and latency").

use verbatim_model::TraceId;

use crate::peer::{Time, Worked};

/// Where a trace began, each with what its time is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Began {
    /// The hook saw a key: the key's press time.
    Key(Time),
    /// A reader received an event, at its tell's time, and the listener's
    /// check of it.
    Event {
        /// When the reader received it.
        at: Time,
        /// The listener's check of it.
        check: Check,
    },
    /// Speech reached a mark, at this time.
    Mark(Time),
    /// One of Core's own inputs, at the step that took it: a due, a late
    /// answer, a child's start or end, Core's start.
    Core(Time),
}

impl Began {
    /// Its time.
    #[must_use]
    pub const fn at(&self) -> Time {
        match *self {
            Self::Key(at) | Self::Event { at, .. } | Self::Mark(at) | Self::Core(at) => at,
        }
    }

    /// When what began it was observed outside Core: a key's or a reader's
    /// event's time, as a speech frame gives it.
    #[must_use]
    pub const fn observed(&self) -> Option<Time> {
        match *self {
            Self::Key(at) | Self::Event { at, .. } => Some(at),
            Self::Mark(_) | Self::Core(_) => None,
        }
    }
}

/// Whether the listener checked an event, with the worker job that did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Check {
    /// One worker job checked it.
    Checked(Worked),
    /// No worker checked it: an outpost's tell, or the listener's MSAA one.
    Unchecked,
}

/// A trace's cause: its id, where it began, and the step that took the
/// input it began from. It never changes once made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Cause {
    trace: TraceId,
    began: Began,
    stepped: Time,
}

impl Cause {
    /// Trace `trace`, begun as `began` and taken at the step of `stepped`.
    #[must_use]
    pub const fn new(trace: TraceId, began: Began, stepped: Time) -> Self {
        Self {
            trace,
            began,
            stepped,
        }
    }

    /// Its trace.
    #[must_use]
    pub const fn trace(&self) -> TraceId {
        self.trace
    }

    /// Where it began.
    #[must_use]
    pub const fn began(&self) -> Began {
        self.began
    }

    /// The step that took its input.
    #[must_use]
    pub const fn stepped(&self) -> Time {
        self.stepped
    }
}

/// The last key Core took before it said something, which the latency line
/// times the speech after it from. A key still on its way to Core is not
/// counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SeenKey {
    /// No key yet.
    NoneYet,
    /// A key the hook saw at this time, on the run's clock.
    Pressed(Time),
}
