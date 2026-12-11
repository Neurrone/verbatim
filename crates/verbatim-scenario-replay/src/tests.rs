//! The replay's whole-recording checks.

use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;

use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Gap, Kind, Line};
use verbatim_recording::memory::Memory;

use super::lost;
use crate::judge::Judge;
use crate::recording::Process;

/// A process whose log a recorder wrote one clock read into.
fn written() -> Process {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    memory.recorder.now(|| 5);
    Process::of(memory.log().unwrap())
}

/// A log that lost lines in a `gap` fails the scenario, and one that lost
/// none does not.
#[test]
fn a_gap_is_a_miss() {
    let whole = written();
    let mut judge = Judge::default();
    lost(&[Rc::new(whole)], &mut judge);
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);

    let mut gapped = written();
    let last = gapped.lines.last().unwrap().clone();
    gapped.lines.push(Line {
        kind: Kind::Gap(Gap {
            lost: NonZeroU64::new(3).unwrap(),
        }),
        ..last
    });
    lost(&[Rc::new(gapped)], &mut judge);
    assert_eq!(judge.misses.len(), 1, "{:?}", judge.misses);
    assert!(
        judge.misses[0].contains("lost 3 lines"),
        "{:?}",
        judge.misses
    );
}
