//! A thread's turns: one value of them at a time, and none after they are over.

use std::convert::Infallible;

use super::super::carrier::Carrier;
use super::super::{ClockApi, LiveTurns, Over, Stamped};
use super::{Kind, Stamp, Written};

/// A clock that always reads the same.
#[derive(Debug)]
struct Still;

impl ClockApi for Still {
    type Unread = Infallible;

    fn now(&mut self) -> Result<u64, Self::Unread> {
        Ok(0)
    }
}

/// A thread's turns are opened by one value at a time, which a second ask
/// leaves in place, and are free again once it goes.
#[test]
fn a_thread_has_one_turns_at_a_time() {
    let written = Written::new();
    let turns = || LiveTurns::of_thread(Still, Carrier::of(written));
    let first = turns().expect("the thread's first");
    assert!(turns().is_err(), "a second beside it");
    assert!(turns().is_err(), "a third, the second's ask over");
    std::thread::scope(|scope| {
        let other = scope.spawn(|| turns().is_ok());
        assert!(other.join().unwrap(), "another thread's own");
    });
    drop(first);
    assert!(turns().is_ok(), "free again");
}

/// A thread whose turns are over still writes what it takes, and opens no turn
/// again; one whose turns were only let go may.
#[test]
fn a_thread_whose_turns_are_over_opens_none_again() {
    let written = Written::new();
    let opened = || LiveTurns::of_thread(Still, Carrier::of(written));
    drop(opened().expect("the one"));
    let after = opened().expect("the one, let go before").over(&Over::Exit);
    let stamp = Stamp::Key { seq: 7, place: 0 };
    assert_eq!(after.take(Stamped::new(stamp, "an item")), "an item");
    assert!(opened().is_err());
    assert_eq!(written.lines(), [Kind::Over, Kind::Take(stamp)]);
}
