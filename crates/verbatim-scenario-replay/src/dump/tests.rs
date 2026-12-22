//! A dump some of whose sections are unusable, over rings a recorder wrote.

use std::fs;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use verbatim_recording::dump::{CopyRecord, DUMP_FILE, DumpRecord, SectionRecord, ring_file};
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::ring::{copy, ring};
use verbatim_test_temp::TempFolder;

use super::{NotRun, WhyNotRun, load};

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
}

/// Writes into `folder` the dump of one short log for each of `sections`.
fn write(folder: &Path, sections: &[(LogId, Copy)]) {
    let mut record = DumpRecord {
        sections: Vec::new(),
    };
    for (log, became) in sections {
        let words: Arc<[AtomicU64]> = (0..2_048).map(|_| AtomicU64::new(0)).collect();
        let (sink, store) = ring(Arc::clone(&words), 64).unwrap();
        let memory = Memory::teeing(*log, Box::new(sink), Box::new(store)).unwrap();
        memory.recorder.clock(5);
        let copied = copy(&*words);
        let mut image: Vec<u8> = copied.used().iter().flat_map(|w| w.to_le_bytes()).collect();
        if *became == Copy::Damaged {
            image.truncate(image.len() - 3);
        }
        if matches!(became, Copy::Whole | Copy::Damaged) {
            fs::write(folder.join(ring_file(*log)), image).unwrap();
        }
        let copy = if *became == Copy::Failed {
            CopyRecord::Failed {
                why: "access denied".to_owned(),
            }
        } else {
            CopyRecord::Copied {
                clock_us: u64::MAX,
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
        write(&folder, &[(CORE, became), (outpost(1), Copy::Whole)]);
        let refused = load(&folder).unwrap_err();
        assert!(refused.contains(&CORE.to_string()), "{became:?}: {refused}");
    }
}
