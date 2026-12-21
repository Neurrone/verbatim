//! The split of a recording by its Cores.

use std::num::{NonZeroU32, NonZeroU64};

use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::load::Folder;
use verbatim_recording::memory::Memory;

use super::{Part, Unsplit, split};

fn core(generation: u32) -> LogId {
    LogId::Core {
        pid: NonZeroU32::new(100 + generation).unwrap(),
        generation: NonZeroU32::new(generation).unwrap(),
    }
}

fn reader(generation: u32, peer: u64) -> LogId {
    LogId::Reader {
        role: ReaderRole::Listener,
        pid: NonZeroU32::new(200 + generation).unwrap(),
        generation: NonZeroU32::new(generation).unwrap(),
        peer: NonZeroU64::new(peer).unwrap(),
    }
}

/// A recording of the logs `ids`, each written by a recorder.
fn folder(ids: &[LogId]) -> Folder {
    let logs = ids
        .iter()
        .map(|id| Memory::start(*id).unwrap().log().unwrap());
    Folder {
        logs: logs.collect(),
    }
}

fn ids(part: &Part) -> Vec<LogId> {
    part.logs().map(|log| log.id).collect()
}

/// A recording of one Core is one part that holds every log in the loader's
/// order.
#[test]
fn a_recording_of_one_core_is_one_whole_part() {
    let whole = [LogId::Guardian, core(1), reader(1, 1), reader(1, 2)];
    let split = split(folder(&whole)).unwrap();
    let [part] = split.parts.as_slice() else {
        panic!("{:?}", split.parts);
    };
    assert_eq!(ids(part), whole);
    assert_eq!(part.core().id, core(1));
    assert_eq!(split.coreless, []);
}

/// Each Core's part holds its own log, its own readers' and the guardian's,
/// though two Cores number their readers alike, and the parts come in the
/// order of their generations.
#[test]
fn each_core_has_its_own_readers_and_the_guardian() {
    let logs = [
        LogId::Guardian,
        core(2),
        core(10),
        reader(10, 1),
        reader(2, 1),
    ];
    let split = split(folder(&logs)).unwrap();
    let parts: Vec<_> = split.parts.iter().map(ids).collect();
    assert_eq!(
        parts,
        [
            vec![LogId::Guardian, core(2), reader(2, 1)],
            vec![LogId::Guardian, core(10), reader(10, 1)],
        ]
    );
    assert_eq!(split.parts[1].generation().get(), 10);
}

/// Readers with no Core's log are no part, and their miss names their
/// generation and each of them; a recording with no Core at all, or with two
/// of one generation, is not split.
#[test]
fn readers_with_no_core_are_a_miss_that_names_their_generation() {
    let split_one = split(folder(&[core(1), reader(1, 1), reader(2, 1)])).unwrap();
    assert_eq!(split_one.parts.len(), 1);
    let [coreless] = split_one.coreless.as_slice() else {
        panic!("{:?}", split_one.coreless);
    };
    let miss = coreless.to_string();
    assert!(miss.contains("generation 2's Core"), "{miss}");
    assert!(miss.contains(&reader(2, 1).to_string()), "{miss}");

    let none = split(folder(&[LogId::Guardian, reader(1, 1)]));
    assert_eq!(none.unwrap_err(), Unsplit::NoCore);
    let twice = split(folder(&[core(1), core(1)]));
    assert_eq!(twice.unwrap_err(), Unsplit::ManyCores(NonZeroU32::MIN));
}
