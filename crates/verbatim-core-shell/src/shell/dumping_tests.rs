//! Core's shell's dumps, written by its real dump thread into a folder of
//! each test's own, from a section with no ring, whose copy is noted as
//! failed and the dump still written.

use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use verbatim_core_shell_logic::ExitRead;
use verbatim_live::core_shell::door::dump::Traced;
use verbatim_protocol::peer::end::{EndWhy, ReaderEnd};
use verbatim_recording::dump::{DUMP_FILE, PART};
use verbatim_recording::ids::LogId;
use verbatim_test_temp::TempFolder;
use verbatim_win32::section::Section;

use super::{Dumping, Dumps};

/// How long a test waits for its dump thread.
const BOUND: Duration = Duration::from_secs(10);

/// A traced shell's dumps into `folder`, Core's own section one of 64 KiB.
pub(crate) fn dumping(folder: &TempFolder) -> Dumping {
    let log = LogId::Core {
        pid: NonZeroU32::new(std::process::id()).expect("a process id"),
        generation: NonZeroU32::MIN,
    };
    let own = Traced::new(log, Section::new(64 * 1024).expect("a section"));
    Dumping::new(Dumps::traced(folder.to_path_buf(), Some(own)))
}

/// The entries of `folder`, by name.
pub(crate) fn entries(folder: &TempFolder) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder.path())
        .expect("the folder reads")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

/// Two dumps started in one turn, as at two children's ends in one batch,
/// are both written whole: their names differ by the dump thread's count,
/// not by the time.
#[test]
fn two_dumps_started_in_one_turn_are_both_written() {
    let folder = TempFolder::new("core-shell-two-dumps");
    let mut dumps = dumping(&folder);
    for _ in 0..2 {
        dumps.child_ended(
            ExitRead::Code(EndWhy::Hung.code()),
            (None, Vec::new()),
            || {},
        );
    }
    let _ = dumps.finish(Instant::now() + BOUND);
    let names = entries(&folder);
    assert_eq!(names.len(), 2, "{names:?}");
    for name in &names {
        assert!(!name.ends_with(PART), "{names:?}");
        assert!(folder.join(name).join(DUMP_FILE).is_file(), "{name}");
    }
}

/// At Core's exit, a dump still being written is waited for: once
/// `finish` returns, its folder is whole and no part is left.
#[test]
fn a_dump_being_written_at_the_exit_is_waited_for() {
    let folder = TempFolder::new("core-shell-exit-dump");
    let mut dumps = dumping(&folder);
    dumps.child_ended(
        ExitRead::Code(EndWhy::Hung.code()),
        (None, Vec::new()),
        || {},
    );
    let _ = dumps.finish(Instant::now() + BOUND);
    let names = entries(&folder);
    let [name] = names.as_slice() else {
        panic!("one dump: {names:?}");
    };
    assert!(folder.join(name).join(DUMP_FILE).is_file(), "{names:?}");
}

/// The hook's ring is drained for a dumped end, before its dump is sent,
/// and not for an end that is not dumped.
#[test]
fn a_dumped_end_drains_the_hooks_ring() {
    let folder = TempFolder::new("core-shell-drain");
    let mut dumps = dumping(&folder);
    let mut drained = 0;
    dumps.child_ended(
        ExitRead::Code(ReaderEnd::PipeClosed.code()),
        (None, Vec::new()),
        || drained += 1,
    );
    assert_eq!(drained, 0, "a clean end is not dumped");
    dumps.child_ended(
        ExitRead::Code(EndWhy::Hung.code()),
        (None, Vec::new()),
        || {
            drained += 1;
        },
    );
    assert_eq!(drained, 1);
    let _ = dumps.finish(Instant::now() + BOUND);
}

/// A shell tested alone writes no dump, and drains nothing.
#[test]
fn an_untraced_shell_writes_no_dump() {
    let mut dumps = Dumping::new(Dumps::untraced());
    assert!(!dumps.dumps_at(ExitRead::Code(EndWhy::Hung.code())));
    dumps.child_ended(
        ExitRead::Code(EndWhy::Hung.code()),
        (None, Vec::new()),
        || {
            panic!("nothing is drained");
        },
    );
    let _ = dumps.finish(Instant::now() + BOUND);
}
