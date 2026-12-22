//! Core's wait for a job's sleep, on the shell's sleep timer.

use std::time::Duration;

use verbatim_core_rewrite::Wake;
use verbatim_protocol::peer::Time;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Take};
use verbatim_recording::memory::Memory;

use super::super::Item;
use super::super::tests::detached_into;
use super::Came;
use crate::tests::{Brought, now, opened};

/// A job's 10 ms sleep ends Core's wait on the shell's sleep timer, not
/// the port's millisecond timeout, and no earlier than its time.
#[test]
fn a_sleep_ends_cores_wait_at_its_time() {
    const SLEEP: u64 = 10_000;
    let recorder = verbatim_recording::recorder::unrecorded();
    let mut shell = detached_into(crate::harness::ReadyEvent::Unnamed, recorder);
    let due = Time(now().0 + SLEEP);
    let came = shell.port.wait(Some(Wake::Sleep(due)), || {});
    let ended = now();
    assert!(
        matches!(came, Ok(Came::Slept(at)) if at == due),
        "the sleep's timer, not the port's timeout, wakes Core: {came:?}"
    );
    assert!(ended >= due, "it ended early, at {ended:?}");
}

/// A 5 ms sleep whose wait an item ended leaves its timer set, and the wake
/// that timer posts ends the wait of the next sleep, of 200 ms, at once:
/// nothing is taken of it, no line written, and the sleep is waited for
/// again, to its time.
#[test]
fn a_sleep_after_an_abandoned_one_ends_at_its_time() {
    use crate::Waits as _;
    // Its lines are timed by the clock that the due is, as a live log's are.
    let memory = Memory::clocked(
        LogId::Core {
            pid: std::num::NonZeroU32::MIN,
            generation: std::num::NonZeroU32::MIN,
        },
        Box::new(|| now().0),
    )
    .expect("a memory recorder");
    let mut shell = detached_into(crate::harness::ReadyEvent::Unnamed, memory.recorder);
    shell
        .inbox
        .outside()
        .send(Item::Hooked)
        .expect("Core's inbox takes it");
    let woken = shell
        .wait(Some(Wake::Sleep(Time(now().0 + 5_000))))
        .expect("the wait");
    let brought = opened(memory.recorder, woken);
    assert!(
        matches!(brought.as_slice(), [Brought::Item(_)]),
        "the item ends the first sleep's wait: {brought:?}"
    );
    let bound = crate::tests::instant() + Duration::from_secs(10);
    while shell.port.sleep.went_off() == 0 {
        assert!(
            crate::tests::instant() < bound,
            "the abandoned timer goes off"
        );
        std::thread::yield_now();
    }
    let due = Time(now().0 + 200_000);
    let mut early = 0;
    let brought = loop {
        let woken = shell.wait(Some(Wake::Sleep(due))).expect("the wait");
        let brought = opened(memory.recorder, woken);
        if !brought.is_empty() {
            break brought;
        }
        early += 1;
    };
    let ended = now();
    assert!(
        matches!(brought.as_slice(), [Brought::Timer]),
        "{brought:?}"
    );
    assert!(ended >= due, "it ended early, at {ended:?}, due {due:?}");
    assert!(early >= 1, "the abandoned sleep's wake ended a wait");
    let lines = memory.log().expect("the log loads").lines;
    let timers = lines
        .iter()
        .filter(|line| matches!(line.line.kind, Kind::Take(Take::Timer { .. })));
    assert_eq!(timers.count(), 1, "a wake that came early writes no line");
}
