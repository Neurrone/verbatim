//! A dump some of whose sections are unusable, over rings a recorder wrote.

use std::fs;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use verbatim_recording::dump::{CopyRecord, DUMP_FILE, DumpRecord, SectionRecord, ring_file};
use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::ring::{copy, ring};
use verbatim_test_temp::TempFolder;

use super::{NoLine, NotRun, PassedOver, WhyNotRun, WhyPassedOver, load};

const CORE: LogId = LogId::Core {
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
};

/// The outpost of peer generation `peer`.
fn outpost(peer: u64) -> LogId {
    LogId::Reader {
        role: ReaderRole::Outpost,
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
        peer: NonZeroU64::new(peer).unwrap(),
    }
}

/// What became of a section on its way into the dump.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Copy {
    /// Copied whole.
    Whole,
    /// Its image lost its last bytes.
    Damaged,
    /// Copied, by the dump's record, with no ring file.
    Absent,
    /// Not copied, by the dump's record.
    Failed,
    /// Copied before its process began it: every word zero.
    Unbegun,
    /// Copied whole, each of its lines written at the dump's cut or after.
    Late,
}

/// The time, on the run's clock, the dumps [`write`] writes are cut at.
const CUT: u64 = 100;

/// What Core did with a message of a reader's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Message {
    /// Its pipe thread read it, and its own thread took it.
    Taken,
    /// Its pipe thread read it, and its own thread had not taken it.
    Read,
}

/// Writes into `folder` the dump of one short log for each of `sections`,
/// Core's holding a message of each of `messages`' readers.
fn write(folder: &Path, sections: &[(LogId, Copy)], messages: &[(LogId, Message)]) {
    let mut record = DumpRecord {
        sections: Vec::new(),
    };
    for (log, became) in sections {
        let words: Arc<[AtomicU64]> = (0..2_048).map(|_| AtomicU64::new(0)).collect();
        if *became != Copy::Unbegun {
            let (sink, store) = ring(Arc::clone(&words), 64).unwrap();
            let at = if *became == Copy::Late { CUT } else { 1 };
            let clock = Box::new(move || at);
            let (sink, store) = (Box::new(sink), Box::new(store));
            let memory = Memory::teeing_clocked(*log, sink, store, clock).unwrap();
            memory.recorder.clock(5);
            if *log == CORE {
                for (child, message) in messages {
                    let pipe = PipeId {
                        child: *child,
                        dir: Dir::ToCore,
                    };
                    let place = NonZeroU32::MIN;
                    let read = memory.recorder.receive(PipePlace { pipe, place }, "up");
                    if *message == Message::Taken {
                        memory.recorder.take(read);
                    }
                }
            }
        }
        let copied = copy(&*words);
        let mut image: Vec<u8> = copied.used().iter().flat_map(|w| w.to_le_bytes()).collect();
        if *became == Copy::Damaged {
            image.truncate(image.len() - 3);
        }
        if !matches!(became, Copy::Absent | Copy::Failed) {
            fs::write(folder.join(ring_file(*log)), image).unwrap();
        }
        let copy = if *became == Copy::Failed {
            CopyRecord::Failed {
                why: "access denied".to_owned(),
            }
        } else {
            CopyRecord::Copied {
                clock_us: CUT,
                written: copied.written().unwrap(),
                reserved: copied.reserved().unwrap(),
                slots: Vec::new(),
            }
        };
        record.sections.push(SectionRecord {
            log: *log,
            ended: false,
            copy,
        });
    }
    fs::write(folder.join(DUMP_FILE), serde_json::to_vec(&record).unwrap()).unwrap();
}

/// A reader whose section is damaged, has no file or was not copied is left
/// out by name with its reason, and every other log of the dump is loaded.
#[test]
fn a_readers_unusable_section_leaves_the_rest_of_the_dump_loaded() {
    let folder = TempFolder::new("dump-unusable-readers");
    write(
        &folder,
        &[
            (outpost(1), Copy::Damaged),
            (CORE, Copy::Whole),
            (outpost(2), Copy::Absent),
            (outpost(3), Copy::Whole),
            (outpost(4), Copy::Failed),
        ],
        &[],
    );
    let dump = load(&folder).unwrap();
    let logs: Vec<LogId> = dump.part.logs().map(|log| log.id).collect();
    assert_eq!(logs, [CORE, outpost(3)]);
    let [damaged, absent, failed] = dump.not_run.as_slice() else {
        panic!("{:?}", dump.not_run);
    };
    let says = |reader: &NotRun, id: LogId, why: &str| {
        let text = reader.to_string();
        assert_eq!(reader.reader, id);
        assert!(text.starts_with(&format!("{id} was not run: ")), "{text}");
        assert!(text.contains(why), "{text}");
    };
    says(damaged, outpost(1), "no whole number of words");
    says(absent, outpost(2), &ring_file(outpost(2)));
    let why = WhyNotRun::NotCopied("access denied".to_owned());
    assert_eq!(failed.why, why);
    says(failed, outpost(4), "access denied");
}

/// Core's own section, damaged, with no file or not copied, refuses the
/// dump, since nothing replays without it.
#[test]
fn cores_unusable_section_refuses_the_dump() {
    for became in [Copy::Damaged, Copy::Absent, Copy::Failed] {
        let folder = TempFolder::new("dump-unusable-core");
        write(&folder, &[(CORE, became), (outpost(1), Copy::Whole)], &[]);
        let refused = load(&folder).unwrap_err();
        assert!(refused.contains(&CORE.to_string()), "{became:?}: {refused}");
    }
}

/// The two ways a reader's copied section holds no line.
const NO_LINE: [(Copy, NoLine); 2] = [
    (Copy::Unbegun, NoLine::NotBegun),
    (Copy::Late, NoLine::NothingBeforeCut),
];

/// A reader whose section holds no line though Core took a message from it
/// is not run, by name with its reason, since what it did is lost.
#[test]
fn a_reader_with_no_line_that_core_took_a_message_from_is_not_run() {
    for (became, no_line) in NO_LINE {
        let folder = TempFolder::new("dump-no-line-taken");
        let sections = [(CORE, Copy::Whole), (outpost(1), became)];
        write(&folder, &sections, &[(outpost(1), Message::Taken)]);
        let dump = load(&folder).unwrap();
        let expected = NotRun {
            reader: outpost(1),
            why: WhyNotRun::Took(no_line),
        };
        assert_eq!(dump.not_run, [expected], "{became:?}");
        assert_eq!(dump.passed_over, [], "{became:?}");
        let text = dump.not_run[0].to_string();
        assert!(text.contains("though Core took a message"), "{text}");
    }
}

/// A reader whose section holds no line and that Core took nothing from, a
/// message still waiting for its thread included, is named and is no miss:
/// it may have been starting as the dump was made.
#[test]
fn a_reader_with_no_line_that_core_took_nothing_from_is_named_alone() {
    for (became, no_line) in NO_LINE {
        for messages in [vec![], vec![(outpost(1), Message::Read)]] {
            let folder = TempFolder::new("dump-no-line-untaken");
            write(
                &folder,
                &[(CORE, Copy::Whole), (outpost(1), became)],
                &messages,
            );
            let dump = load(&folder).unwrap();
            let expected = PassedOver {
                reader: outpost(1),
                why: WhyPassedOver::TookNothing(no_line),
            };
            assert_eq!(dump.not_run, [], "{became:?}");
            assert_eq!(dump.passed_over, [expected], "{became:?}");
        }
    }
}

/// A reader Core took a message from that the dump does not list is named
/// and is no miss; one listed and run, and one Core only read from, are not
/// named.
#[test]
fn a_reader_the_dump_does_not_list_is_named_alone() {
    let folder = TempFolder::new("dump-unlisted");
    write(
        &folder,
        &[(CORE, Copy::Whole), (outpost(1), Copy::Whole)],
        &[
            (outpost(1), Message::Taken),
            (outpost(2), Message::Taken),
            (outpost(3), Message::Read),
        ],
    );
    let dump = load(&folder).unwrap();
    let expected = PassedOver {
        reader: outpost(2),
        why: WhyPassedOver::NotListed,
    };
    assert_eq!(dump.not_run, []);
    assert_eq!(dump.passed_over, [expected]);
}
