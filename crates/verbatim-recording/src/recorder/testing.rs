//! Lines a test writes with no turn and no carrier, to fill a log. Behind the
//! `test-support` feature, which only a dev-dependency enables.

use std::num::NonZeroU64;

use serde::Serialize;
use verbatim_windows_calls::api::passed::ApartmentApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded};

use super::carrier::Start;
use super::route::Route;
use super::{Carrier, Recorder, Stamp, Stamped};
use crate::ids::PipePlace;
use crate::line::{Json, Kind, PartName, Unwritten};

/// What a test hands items on by where nothing records and no turn is
/// under way.
#[must_use]
pub fn by() -> Carrier<Start> {
    Carrier::of(super::unrecorded())
}

/// What a test writes through a recorder of its own.
pub trait TestLines {
    /// Writes a read of the clock, `us`: a line that is no input.
    fn clock(&self, us: u64);

    /// Writes an input line, a `take` of nothing.
    fn input(&self);

    /// Hands `item` on `route` in a `send` line.
    fn send<T: Serialize>(&self, route: Route, item: T) -> Stamped<T>;

    /// Takes `given` in a `take` line.
    fn take<T: Serialize>(&self, given: Stamped<T>) -> T;

    /// Writes the `send` line of the message at `at`.
    fn pipe_send(&self, at: PipePlace);

    /// Writes the `unwritten` line `failed`.
    fn unwritten(&self, failed: Unwritten);

    /// Writes the `receive` line of the message `item`, read at `at`.
    fn receive<T: Serialize>(&self, at: PipePlace, item: T) -> Stamped<T>;

    /// Writes any other line, `kind`, as the calling thread's.
    fn line(&self, kind: &Kind) -> Option<NonZeroU64>;

    /// Writes a root part naming `parts`, of an empty state, whether or not one
    /// is due, and gives its number, where it was written.
    fn root_part(&self, parts: Vec<PartName>) -> Option<NonZeroU64>;

    /// Ends the log as a quit does, with its `stopped` line.
    fn quits(&self);
}

impl TestLines for Recorder {
    fn clock(&self, us: u64) {
        self.write_clock(us);
    }

    fn input(&self) {
        self.take(Stamped::made(Stamp::Key { seq: 1, place: 0 }, ()));
    }

    fn send<T: Serialize>(&self, route: Route, item: T) -> Stamped<T> {
        let stamp = self.write_send(route, &mut || Json::of(&item));
        Stamped::made(stamp, item)
    }

    fn take<T: Serialize>(&self, given: Stamped<T>) -> T {
        let (stamp, item) = given.parts();
        self.write_take(stamp, &mut || Json::of(&item));
        item
    }

    fn pipe_send(&self, at: PipePlace) {
        self.write_pipe_send(at);
    }

    fn unwritten(&self, failed: Unwritten) {
        if let Self::On(log) = self {
            log.write(&Kind::Unwritten(failed));
        }
    }

    fn receive<T: Serialize>(&self, at: PipePlace, item: T) -> Stamped<T> {
        let stamp = self.write_receive(at, &mut || Json::of(&item));
        Stamped::made(stamp, item)
    }

    fn line(&self, kind: &Kind) -> Option<NonZeroU64> {
        match self {
            Self::Off => None,
            Self::On(log) => log.write(kind),
        }
    }

    fn root_part(&self, parts: Vec<PartName>) -> Option<NonZeroU64> {
        match self {
            Self::Off => None,
            Self::On(log) => log.root_part(Json::of(&()).ok()?, parts),
        }
    }

    fn quits(&self) {
        self.quit();
    }
}

/// A thread's place in COM whose leaving runs this instead, so that a test can make
/// calls inside one that the replay passes over; joining is refused.
#[derive(Debug)]
pub struct Inside<F>(pub F);

impl<F> Misses for Inside<F> {
    type Miss = std::convert::Infallible;
}

impl<F> Live for Inside<F> {}

impl<F: FnMut()> ApartmentApi for Inside<F> {
    fn join_sta(&mut self) -> std::io::Result<()> {
        Err(std::io::Error::other("refused"))
    }

    fn join_mta(&mut self) -> std::io::Result<()> {
        self.join_sta()
    }

    fn leave(&mut self) {
        (self.0)();
    }
}

/// Runs `run` inside a call that the replay passes over, a line of `recorder`.
pub fn outside(recorder: &'static Recorder, run: impl FnMut()) {
    Recorded::new(Inside(run), recorder).leave();
}
