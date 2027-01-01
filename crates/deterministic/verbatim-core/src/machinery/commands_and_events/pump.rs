//! NVDA's pump, as Core's: the request for one (`requestPump`, `core.py`
//! 1180 to 1199) and the unsorted events, the MSAA events Core has heard and
//! no pump has yet sorted, in NVDA's limiter with #3831's deferral, both
//! `IAccessibleHandler`'s
//! ([`iaccessible_handler`](crate::handlers::iaccessible_handler)).

use std::time::Duration;

use verbatim_protocol::peer::PeerGeneration;

use crate::handlers::iaccessible_handler::internal_win_event_handler::Defer;
use crate::handlers::iaccessible_handler::ordered_win_event_limiter::Limiter;
use crate::machinery::jobs::tickets::Due;

/// `PUMP_MAX_DELAY` (`core.py` 55): a delayed pump runs at most this long
/// after its timer starts.
pub(crate) const PUMP_MAX_DELAY: Duration = Duration::from_millis(10);

/// The pump's request, one value in Core's queue.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) enum Pump {
    /// No pump asked for, nothing unsorted.
    #[default]
    Idle,
    /// A pump is due, `by` saying when, with the MSAA events it will sort.
    Asked { by: By, unsorted: Unsorted },
}

/// When a pump asked for runs.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum By {
    /// At once, as an immediate request asks, from the step stamped
    /// `since`, against which a ready direct job is ordered.
    Now { since: Order },
    /// At its timer, a delayed request made while the queue was free.
    At(Due),
    /// 10 ms after the round that runs ends, a delayed request made while
    /// it ran (`core.py` 1006, 1047 to 1048).
    AfterRound,
    /// The pump job runs now and drains what is unsorted: no request is
    /// left once it takes them.
    Pumping,
}

/// The order in which Core's inputs asked for a pump or made a direct job
/// ready, by which the two are run.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
pub(crate) struct Order(u64);

impl Order {
    /// The order after this one.
    pub(crate) const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// What a request asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Urgency {
    /// A pump at once: a focus, a key or a key's speech cut.
    Now,
    /// A pump within [`PUMP_MAX_DELAY`].
    Delayed,
}

/// The MSAA events no pump has sorted yet.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) enum Unsorted {
    /// None.
    #[default]
    Empty,
    /// The events of the listener's generation `of`, in NVDA's limiter,
    /// with #3831's deferral.
    Heard {
        of: PeerGeneration,
        limiter: Limiter,
        defer: Defer,
    },
}
