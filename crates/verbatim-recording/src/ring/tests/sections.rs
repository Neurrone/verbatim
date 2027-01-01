//! A dump of several sections
//! ([`load_dump_folder`]), over rings real recorders wrote on one clock.

use verbatim_test_temp::TempFolder;

use super::*;
use crate::dump::{CopyRecord, DUMP_FILE, DumpRecord, SectionRecord, ring_file};
use crate::ids::{Dir, PipeId, Places, ReaderRole};
use crate::line::Sent;
use crate::load::{LoadError, Section, load_dump_folder};
use crate::recorder::testing::TestLines as _;

/// The log of the outpost of peer generation `peer`.
fn outpost(peer: u64) -> LogId {
    LogId::Reader {
        role: ReaderRole::Outpost,
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
        peer: NonZeroU64::new(peer).unwrap(),
    }
}

/// One process of a run: its recorder, on the run's clock, and its section.
struct Traced {
    id: LogId,
    recorder: Recorder,
    section: Arc<[AtomicU64]>,
}

/// The process `id`, its ring of `words` words, its lines timed by `clock`.
fn process(id: LogId, words: usize, clock: impl Fn() -> u64 + Send + Sync + 'static) -> Traced {
    let section = section(words);
    let (sink, store) = ring(Arc::clone(&section), 64).unwrap();
    Traced {
        id,
        recorder: started(id, Box::new(sink), Box::new(store), Box::new(clock)),
        section,
    }
}

/// A dump being written, as `verbatim_process_record::recording::dump` writes one:
/// one section after another.
struct Dump {
    folder: TempFolder,
    record: DumpRecord,
}

impl Dump {
    fn new(name: &str) -> Self {
        Self {
            folder: TempFolder::new(name),
            record: DumpRecord {
                sections: Vec::new(),
            },
        }
    }

    /// Copies `section` of `log`.
    fn copy(&mut self, (log, section): (LogId, &[AtomicU64]), ended: bool) {
        let copied = copy(section);
        std::fs::write(self.folder.path().join(ring_file(log)), copied.bytes()).unwrap();
        self.record.sections.push(SectionRecord {
            log,
            ended,
            copy: CopyRecord::Copied {
                written: copied.written().unwrap(),
                reserved: copied.reserved().unwrap(),
                slots: Vec::new(),
            },
        });
    }

    /// Its sections, all loaded.
    fn load(&self) -> Vec<(LogId, Log)> {
        let sections = self.outcomes().into_iter().map(|(id, section)| {
            let Section::Loaded(log) = section else {
                panic!("{id}: {section:?}");
            };
            (id, *log)
        });
        sections.collect()
    }

    /// What came of each section.
    fn outcomes(&self) -> Vec<(LogId, Section)> {
        let text = serde_json::to_vec(&self.record).unwrap();
        std::fs::write(self.folder.path().join(DUMP_FILE), text).unwrap();
        let read = |name: &str| {
            let path = self.folder.path().join(name);
            std::fs::read(&path).map_err(|error| LoadError::Io { path, error })
        };
        load_dump_folder(read).unwrap()
    }
}

/// The places of the messages `log` holds sent and read.
fn messages(log: &Log) -> Vec<(&'static str, u32)> {
    let kinds = log.lines.iter().map(|line| &line.line.kind);
    kinds
        .filter_map(|kind| {
            if let Kind::Send(Sent::Pipe(at)) = kind {
                Some(("sent", at.place.get()))
            } else if let Kind::Receive(receive) = kind {
                Some(("read", receive.at.place.get()))
            } else {
                None
            }
        })
        .collect()
}

/// The log of an unwrapped section.
fn whole(log: &Log) -> &Log {
    assert_eq!(log.lacks, None, "an unwrapped ring");
    log
}

/// Core is copied, then sends a message the outpost has read when it is copied:
/// each log holds all its copy does, so the outpost's holds a message read that
/// Core's holds no line of. A process that had not begun its ring has no log.
#[test]
fn each_section_ends_where_its_copy_does() {
    let core = process(CORE, 2048, || 1);
    let reader = process(outpost(1), 2048, || 1);
    let mut dump = Dump::new("dump-crossed");
    let mut places = Places::new(PipeId {
        child: reader.id,
        dir: Dir::ToChild,
    });
    let [before, after] = [places.next_place(), places.next_place()];
    core.recorder.pipe_send(before);
    let _ = reader.recorder.receive(before, ());
    dump.copy((CORE, &core.section), false);
    core.recorder.pipe_send(after);
    let _ = reader.recorder.receive(after, ());
    dump.copy((reader.id, &reader.section), false);
    let loaded = dump.load();
    let [(_, core), (_, reader)] = loaded.as_slice() else {
        panic!("{loaded:?}");
    };
    assert_eq!(messages(whole(core)), [("sent", 1)]);
    assert_eq!(messages(whole(reader)), [("read", 1), ("read", 2)]);

    let words: Vec<AtomicU64> = (0..2048).map(|_| AtomicU64::new(0)).collect();
    std::fs::write(
        dump.folder.path().join(ring_file(outpost(1))),
        copy(words.as_slice()).bytes(),
    )
    .unwrap();
    let outcomes = dump.outcomes();
    assert!(matches!(outcomes[1].1, Section::NotBegun), "{outcomes:?}");
}

/// A section whose ring is damaged, or whose file is gone, or that was never
/// copied, says so and loses no other.
#[test]
fn a_section_that_does_not_load_loses_no_other() {
    let core = process(CORE, 2048, || 1);
    let readers = [1, 2, 3].map(|peer| process(outpost(peer), 2048, || 1));
    let mut dump = Dump::new("dump-damaged");
    for reader in &readers {
        dump.copy((reader.id, &reader.section), false);
    }
    dump.copy((CORE, &core.section), false);
    let path = |of: &Traced| dump.folder.path().join(ring_file(of.id));
    let mut image = std::fs::read(path(&readers[0])).unwrap();
    // The header's words, in the start region.
    image[..64].fill(0xff);
    std::fs::write(path(&readers[0]), image).unwrap();
    std::fs::remove_file(path(&readers[1])).unwrap();
    dump.record.sections[2].copy = CopyRecord::Failed {
        why: "no room".to_owned(),
    };
    let outcomes = dump.outcomes();
    let [damaged, gone, uncopied, core] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    assert!(matches!(damaged.1, Section::Rejected(_)), "{damaged:?}");
    assert!(
        matches!(gone.1, Section::Rejected(LoadError::Io { .. })),
        "{gone:?}"
    );
    assert!(matches!(&uncopied.1, Section::NotCopied(why) if why == "no room"));
    assert!(
        matches!(&core.1, Section::Loaded(log) if log.lacks.is_none()),
        "{core:?}"
    );
}
