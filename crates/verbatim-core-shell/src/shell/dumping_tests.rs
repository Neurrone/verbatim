//! Core's shell's dumps, written by its real dump thread into a folder of
//! each test's own, from a section with no ring, whose copy is noted as
//! failed and the dump still written.

use std::num::NonZeroU32;
use std::time::Duration;

use verbatim_core_shell_logic::ExitRead;
use verbatim_live::core_shell::door::dump::Traced;
use verbatim_live::core_shell::door::launch::Own;
use verbatim_process::recording::copier::Copier;
use verbatim_process::recording::dump::ToCopy;
use verbatim_protocol::peer::end::{EndWhy, ReaderEnd};
use verbatim_recording::copying::{LOGS, Rest, rest_file};
use verbatim_recording::dump::{DUMP_FILE, PART};
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;
use verbatim_recording::ring::{RingReader, SLOT_BYTES, ring};
use verbatim_test_temp::TempFolder;
use verbatim_win32::section::Section;

use super::{Asked, DumpReason, DumpedProcess, Dumping, Dumps, Ended, reason};
use verbatim_protocol::peer::end::FAST_FAIL;

/// How long a test waits for its dump thread.
const BOUND: Duration = Duration::from_secs(10);

/// A traced shell's dumps into `folder`, Core's own section one of 64 KiB.
pub(crate) fn dumping(folder: &TempFolder) -> Dumping {
    let log = LogId::Core {
        pid: NonZeroU32::new(std::process::id()).expect("a process id"),
        generation: NonZeroU32::MIN,
    };
    let own = Own {
        traced: Traced::new(log, Section::new(64 * 1024).expect("a section")),
        copier: None,
    };
    Dumping::new(Dumps::of(folder.to_path_buf(), None, Some(own)).to)
}

/// What an unlinked, untraced child leaves.
fn nothing_left() -> Ended {
    Ended {
        process: DumpedProcess::core(NonZeroU32::MIN, NonZeroU32::MIN),
        ring: None,
        watch: None,
    }
}

/// Which exits are dumped, and each dump's reason: a defect's or Core's own
/// end of a wanted child whether or not its snapshot was asked for, any other
/// only where it was. A clean end, and Core's, are named by whether the child
/// crashed.
#[test]
fn an_exit_is_dumped_for_its_end_or_its_snapshot() {
    let (crashed, unrecorded) = (Some(Asked::Crashed), Some(Asked::Unrecorded));
    // A defect's reason is its own, asked for or not.
    for (read, reason_of_end) in [
        (ExitRead::Code(0xC000_0005), DumpReason::Crashed),
        (ExitRead::Code(FAST_FAIL), DumpReason::FastFail),
        (ExitRead::Code(1), DumpReason::UnknownEnd),
        (
            ExitRead::Code(ReaderEnd::Panicked.code()),
            DumpReason::Panicked,
        ),
        (
            ExitRead::Code(ReaderEnd::Defect.code()),
            DumpReason::Deliberate,
        ),
        (
            ExitRead::Code(ReaderEnd::Malformed.code()),
            DumpReason::Deliberate,
        ),
    ] {
        for asked in [None, crashed, unrecorded] {
            assert_eq!(
                reason(read, asked),
                Some(reason_of_end),
                "{read:?} {asked:?}"
            );
        }
    }
    let (hung, unwanted) = (EndWhy::Hung.code(), EndWhy::Unwanted.code());
    // Each other end: with no ask, with a crash's, and with no record.
    let then_ended = [
        None,
        Some(DumpReason::CrashedThenEnded),
        Some(DumpReason::HungThenEnded),
    ];
    for (read, reasons) in [
        (
            ExitRead::Code(hung),
            [
                Some(DumpReason::EndedByCore),
                Some(DumpReason::CrashedThenEnded),
                Some(DumpReason::EndedByCore),
            ],
        ),
        (
            ExitRead::Code(unwanted),
            [
                None,
                Some(DumpReason::CrashedThenEnded),
                Some(DumpReason::EndedByCore),
            ],
        ),
        (
            ExitRead::Unread(5),
            [None, Some(DumpReason::Unread), Some(DumpReason::Unread)],
        ),
        (
            ExitRead::Unopened(5),
            [None, Some(DumpReason::Unread), Some(DumpReason::Unread)],
        ),
        (ExitRead::Code(ReaderEnd::PipeClosed.code()), then_ended),
        (ExitRead::Code(ReaderEnd::PipeBroke.code()), then_ended),
        (ExitRead::Code(ReaderEnd::StartFailed.code()), then_ended),
        (ExitRead::Code(ReaderEnd::ProgramGone.code()), then_ended),
    ] {
        for (asked, expected) in [None, crashed, unrecorded].into_iter().zip(reasons) {
            assert_eq!(reason(read, asked), expected, "{read:?} {asked:?}");
        }
    }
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
            nothing_left(),
            None,
            Vec::new,
            || {},
        );
    }
    let _ = dumps.finish(crate::tests::instant() + BOUND);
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
        nothing_left(),
        None,
        Vec::new,
        || {},
    );
    let _ = dumps.finish(crate::tests::instant() + BOUND);
    let names = entries(&folder);
    let [name] = names.as_slice() else {
        panic!("one dump: {names:?}");
    };
    assert!(folder.join(name).join(DUMP_FILE).is_file(), "{names:?}");
}

/// The hook's key records are drained for a dumped end, before its dump is sent,
/// and not for an end that is not dumped.
#[test]
fn a_dumped_end_drains_the_hooks_ring() {
    let folder = TempFolder::new("core-shell-drain");
    let mut dumps = dumping(&folder);
    let mut drained = 0;
    dumps.child_ended(
        ExitRead::Code(ReaderEnd::PipeClosed.code()),
        nothing_left(),
        None,
        Vec::new,
        || drained += 1,
    );
    assert_eq!(drained, 0, "a clean end is not dumped");
    dumps.child_ended(
        ExitRead::Code(EndWhy::Hung.code()),
        nothing_left(),
        None,
        Vec::new,
        || {
            drained += 1;
        },
    );
    assert_eq!(drained, 1);
    let _ = dumps.finish(crate::tests::instant() + BOUND);
}

/// A shell tested alone writes no dump, and drains nothing.
#[test]
fn an_untraced_shell_writes_no_dump() {
    let mut dumps = Dumping::new(Dumps::untraced().to);
    dumps.child_ended(
        ExitRead::Code(EndWhy::Hung.code()),
        nothing_left(),
        None,
        Vec::new,
        || {
            panic!("nothing is drained");
        },
    );
    let _ = dumps.finish(crate::tests::instant() + BOUND);
}

/// What the recording lacks of a child's ring is saved once the child has
/// ended, however it did, and not while it may still write: its log would then
/// pass for whole where the rest ends.
#[test]
fn a_child_s_rest_is_saved_only_once_it_has_ended() {
    let id = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    };
    for ended in [true, false] {
        let folder = TempFolder::new("core-shell-rest");
        let logs = folder.join(LOGS);
        std::fs::create_dir(&logs).expect("the logs' folder");
        let section = Section::new(1 << 20).expect("a section");
        let view = || section.map().expect("a view");
        let (sink, store) = ring(view(), SLOT_BYTES).expect("a ring");
        let _memory = Memory::teeing(id, Box::new(sink), Box::new(store)).expect("a recorder");
        let copying = RingReader::of(view()).expect("the ring begun");
        let copier = Copier::start(copying, &logs, id).expect("a copier");
        assert!(copier.finish(BOUND));
        let recording = Some(folder.to_path_buf());
        let mut dumps = Dumping::new(Dumps::of(folder.join("dumps"), None, None).to);
        let left = Ended {
            ring: Some(ToCopy {
                traced: Traced::new(id, section),
                ended,
            }),
            ..nothing_left()
        };
        let clean = ExitRead::Code(ReaderEnd::PipeClosed.code());
        dumps.child_ended(clean, left, recording, Vec::new, || {});
        let _ = dumps.finish(crate::tests::instant() + BOUND);
        assert_eq!(logs.join(rest_file(id, Rest::Ended)).exists(), ended);
    }
}
