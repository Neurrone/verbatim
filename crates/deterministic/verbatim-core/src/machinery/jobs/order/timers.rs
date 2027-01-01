//! Times, each with what its user does then.

use std::collections::BTreeMap;

use verbatim_protocol::peer::Time;

/// A timer's number, never used twice.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct TimerNumber(u64);

/// The timers, each until it fires or is cancelled.
#[derive(Debug)]
pub struct Timers<T> {
    last: u64,
    waiting: BTreeMap<TimerNumber, (Time, T)>,
}

impl<T> Default for Timers<T> {
    fn default() -> Self {
        Self::from_parts(0, BTreeMap::new())
    }
}

impl<T> Timers<T> {
    /// The last number given, and the timers that wait, for its user to save.
    #[must_use]
    pub const fn parts(&self) -> (u64, &BTreeMap<TimerNumber, (Time, T)>) {
        (self.last, &self.waiting)
    }

    /// The timers whose parts [`Self::parts`] gave, restored.
    #[must_use]
    pub const fn from_parts(last: u64, waiting: BTreeMap<TimerNumber, (Time, T)>) -> Self {
        Self { last, waiting }
    }

    /// A timer that does `what` at `time`.
    pub fn add(&mut self, time: Time, what: T) -> TimerNumber {
        self.last = self.last.saturating_add(1);
        let number = TimerNumber(self.last);
        self.waiting.insert(number, (time, what));
        number
    }

    /// The earliest timer due by `now`, which leaves the table.
    pub fn fire(&mut self, now: Time) -> Option<(TimerNumber, T)> {
        let (time, timer) = self.first()?;
        if time > now {
            return None;
        }
        self.waiting.remove(&timer).map(|(_, what)| (timer, what))
    }

    /// Cancels `timer`.
    pub fn cancel(&mut self, timer: TimerNumber) {
        self.waiting.remove(&timer);
    }

    /// Cancels each that does what `which` says.
    pub fn cancel_each(&mut self, which: impl Fn(&T) -> bool) {
        self.waiting.retain(|_, (_, what)| !which(what));
    }

    /// When `timer` is due, while it waits.
    #[must_use]
    pub fn time_of(&self, timer: TimerNumber) -> Option<Time> {
        self.waiting.get(&timer).map(|(time, _)| *time)
    }

    /// What each that waits does.
    pub fn waiting(&self) -> impl Iterator<Item = &T> {
        self.waiting.values().map(|(_, what)| what)
    }

    /// When the earliest is due, and what it does.
    #[must_use]
    pub fn earliest(&self) -> Option<(Time, &T)> {
        let (_, timer) = self.first()?;
        self.waiting.get(&timer).map(|(time, what)| (*time, what))
    }

    /// The earliest, the first added of two at one time.
    fn first(&self) -> Option<(Time, TimerNumber)> {
        self.waiting
            .iter()
            .map(|(timer, (time, _))| (*time, *timer))
            .min()
    }
}
