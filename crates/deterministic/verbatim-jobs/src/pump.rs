//! When a pump runs: NVDA's `requestPump` (`core.py` 1180 to 1199), as a
//! state, with what the pump is to sort.

/// The pump's request.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Pump<B, D> {
    /// No pump asked for, nothing unsorted.
    #[default]
    Idle,
    /// A pump is due, `by` saying when, with what it is to sort: so nothing is
    /// heard with no pump to come.
    Asked { by: By<D>, unsorted: Unsorted<B> },
}

/// When a pump asked for runs.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub enum By<D> {
    /// At once, as an immediate request asks, asked as `since`, against which
    /// a job that runs ahead is ordered.
    Now { since: Order },
    /// At its timer, a delayed request made while nothing ran.
    At(D),
    /// A delay after the round that runs ends, a delayed request made while it
    /// ran (`core.py` 1006, 1047 to 1048).
    AfterRound,
    /// The pump's job runs, and has not taken what it sorts: no request is
    /// left once it does, and what it never takes is for a pump after the
    /// round.
    Pumping,
}

/// What was heard and no pump has sorted yet.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Unsorted<B> {
    /// Nothing.
    #[default]
    Empty,
    /// This.
    Heard(B),
}

impl<B> Unsorted<B> {
    /// What was heard, if anything.
    pub(super) fn heard(self) -> Option<B> {
        match self {
            Self::Empty => None,
            Self::Heard(heard) => Some(heard),
        }
    }
}

/// The order in which a pump was asked for and the jobs that run ahead became
/// ready, by which they are run.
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
pub struct Order(u64);

impl Order {
    /// This order, and the one after it in its place.
    pub(super) const fn stamp(&mut self) -> Self {
        let order = *self;
        self.0 = self.0.saturating_add(1);
        order
    }
}

/// What a request for a pump asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urgency {
    /// A pump at once.
    Now,
    /// A pump within the delay of the timer given with it.
    Delayed,
}
