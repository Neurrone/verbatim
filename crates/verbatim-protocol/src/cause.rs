//! What began a chain of Core's work, and when: its trace and its cause
//! (`docs/design/logging-latency.md`, section 4.1).

use std::num::NonZeroU64;

use crate::peer::{Time, Worked};

/// Core's number for a trace: a numbered chain of the work Core does for
/// one cause, from a key, a reader's event, a speech mark or one of Core's
/// own inputs, to whatever it says. Core's reducer numbers them, from 1 in
/// each Core run, so a number recurs after a Core restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TraceNumber(NonZeroU64);

impl TraceNumber {
    /// The trace after `last`, the first when there is none.
    #[must_use]
    pub const fn after(last: Option<Self>) -> Self {
        match last {
            Some(Self(last)) => Self(last.saturating_add(1)),
            None => Self(NonZeroU64::MIN),
        }
    }

    /// The trace numbered `number`, for a test that begins past the first.
    #[cfg(any(test, feature = "fixtures"))]
    #[must_use]
    pub const fn fixture(number: NonZeroU64) -> Self {
        Self(number)
    }

    /// Its number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

impl std::fmt::Display for TraceNumber {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

/// Where a trace began, each with what its time is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}

/// Whether the listener checked an event, with the worker job that did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// One worker job checked it.
    Checked(Worked),
    /// No worker checked it: an outpost's tell, or the listener's MSAA one.
    Unchecked,
}

/// A trace's cause: its number, where it began, and the step that took the
/// input it began from. It never changes once made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cause {
    trace: TraceNumber,
    began: Began,
    stepped: Time,
}

impl Cause {
    /// Trace `trace`, begun as `began` and taken at the step of `stepped`.
    #[must_use]
    pub const fn new(trace: TraceNumber, began: Began, stepped: Time) -> Self {
        Self {
            trace,
            began,
            stepped,
        }
    }

    /// Its trace.
    #[must_use]
    pub const fn trace(&self) -> TraceNumber {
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
