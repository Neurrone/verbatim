//! The gate a counted call passes, which refuses it once its worker is given up.

use std::fmt::Debug;

use super::Objects;
use super::others::LinkApi;
use super::replay::Replayed;

/// What a counted call counts as (`books/dev/src/reference/performance.md`,
/// "What counts as a call"): each gated API's kinds say it, by one
/// exhaustive match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counted {
    /// A UI Automation call the application's provider answers.
    Uia,
    /// A UI Automation call that also connects to a window by its handle.
    UiaConnecting,
    /// An MSAA call.
    Msaa,
    /// A window message the application's window procedure answers.
    WindowMessage,
}

/// What counts the calls a [`Gated`] lets through.
pub trait Count {
    /// Counts one call let through.
    fn count(&mut self, counted: Counted);
}

/// The gate's state: open until its worker is abandoned, and never open
/// again after (`books/dev/src/explanation/design/recording.md`, "What is recorded, and where").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Calls are made.
    Open,
    /// The worker was abandoned: no counted call is made.
    Abandoned,
}

/// Why a gated call was not answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unmade<M> {
    /// The gate refused it: its worker was abandoned, and it was not made.
    Refused,
    /// A replayed call the recording does not answer.
    Missed(M),
}

/// The APIs a deciding layer calls, behind its gate: every counted call is
/// asked of the gate first, through [`LinkApi::abandoned`], and counted
/// once let through. The gated APIs' calls are its inherent methods, so
/// that none is made around the gate; the others are made straight through.
#[derive(Debug)]
pub struct Gated<A, C> {
    pub(super) api: A,
    gate: Gate,
    count: C,
}

impl<A, C> Gated<A, C> {
    /// `api` behind an open gate, counting into `count`.
    pub const fn new(api: A, count: C) -> Self {
        Self {
            api,
            gate: Gate::Open,
            count,
        }
    }

    /// The gate's state.
    #[must_use]
    pub const fn gate(&self) -> Gate {
        self.gate
    }

    /// The count of the calls let through.
    pub const fn count_mut(&mut self) -> &mut C {
        &mut self.count
    }

    /// Ends it, giving back the APIs it gated.
    pub fn into_api(self) -> A {
        self.api
    }
}

impl<S, C> Gated<Replayed<S>, C> {
    /// The replay's source, to change.
    pub const fn source_mut(&mut self) -> &mut S {
        self.api.source_mut()
    }
}

impl<A: LinkApi, C: Count> Gated<A, C> {
    /// Lets a call counted as `counted` through, or refuses it. Once
    /// refused, every later
    /// counted call is refused without asking again, since a worker
    /// abandoned is never charged again.
    pub(super) fn admit(&mut self, counted: Counted) -> Result<(), Unmade<A::Miss>> {
        match self.gate {
            Gate::Abandoned => return Err(Unmade::Refused),
            Gate::Open => {}
        }
        if self.api.abandoned().map_err(Unmade::Missed)? {
            self.gate = Gate::Abandoned;
            return Err(Unmade::Refused);
        }
        self.count.count(counted);
        Ok(())
    }
}

impl<A: Objects, C> Objects for Gated<A, C> {
    type Element = A::Element;
    type Range = A::Range;
    type Object = A::Object;
    type Ia2 = A::Ia2;
    type Process = A::Process;
    type Request = A::Request;
    type Walker = A::Walker;
    type Condition = A::Condition;
    type Pattern = A::Pattern;
    type Ending = A::Ending;
    type Blob = A::Blob;
    type Miss = A::Miss;
}
