//! A dump of several sections cut at its common window
//! ([`load_dump_folder`]), over rings real recorders wrote on one clock.

use verbatim_test_temp::TempFolder;

use super::*;
use crate::dump::{CopyRecord, DUMP_FILE, DumpRecord, SectionRecord, ring_file};
use crate::ids::{Dir, PipeId, Places, ReaderRole};
use crate::line::{Json, PartName, Sent};
use crate::load::{Ending, load_dump_folder};
use crate::recorder::Checkpoints;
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

/// A dump being written, as `verbatim_process::recording::dump` writes one:
/// each section's bound read just before its copy.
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

    /// Copies `section` of `log`, its bound `clock_us`.
    fn copy(&mut self, (log, section): (LogId, &[AtomicU64]), ended: bool, clock_us: u64) {
        let copied = copy(section);
        std::fs::write(self.folder.path().join(ring_file(log)), copied.bytes()).unwrap();
        self.record.sections.push(SectionRecord {
            log,
            ended,
            copy: CopyRecord::Copied {
                clock_us,
                written: copied.written().unwrap(),
                reserved: copied.reserved().unwrap(),
                slots: Vec::new(),
            },
        });
    }

    fn load(&self) -> Vec<(LogId, Dumped)> {
        let text = serde_json::to_vec(&self.record).unwrap();
        std::fs::write(self.folder.path().join(DUMP_FILE), text).unwrap();
        load_dump_folder(self.folder.path()).unwrap()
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
fn whole(dumped: &Dumped) -> &Log {
    let Dumped::FromStart(log) = dumped else {
        panic!("an unwrapped ring: {dumped:?}");
    };
    log
}

/// Core is copied at 20, then sends a message the outpost has read when it
/// is copied at 30: the message is in neither log, as is one Core sent
/// between its clock read and its copy; the one before the bound is in
/// both, and the outpost's own, which Core had not read, was in flight. An
/// ended process's lines before the bound are all kept, and its log is not
/// cut; a process that began after the bound, or had not begun, is left out.
#[test]
fn a_dump_is_cut_at_the_least_bound_of_its_live_sections() {
    let time = Arc::new(AtomicU64::new(1));
    let clock = || {
        let time = Arc::clone(&time);
        move || time.load(Ordering::Relaxed)
    };
    let at = |us| time.store(us, Ordering::Relaxed);
    let mut dump = Dump::new("dump-cut");
    let core = process(CORE, 2048, clock());
    let reader = process(outpost(1), 2048, clock());
    let ended = process(outpost(2), 2048, clock());
    let places = |dir| {
        Places::new(PipeId {
            child: reader.id,
            dir,
        })
    };
    let (mut down, mut up) = (places(Dir::ToChild), places(Dir::ToCore));
    let place = down.next_place();
    at(10);
    core.recorder.pipe_send(place);
    at(11);
    let _ = reader.recorder.receive(place, "a message");
    at(12);
    reader.recorder.pipe_send(up.next_place());
    at(15);
    ended.recorder.clock(15);
    // Core's clock is read at 20, and its copy holds a line of 20.
    let place = down.next_place();
    at(20);
    core.recorder.pipe_send(place);
    dump.copy((CORE, &core.section), false, 20);
    at(21);
    let _ = reader.recorder.receive(place, "a message");
    let place = down.next_place();
    at(25);
    core.recorder.pipe_send(place);
    let _ = reader.recorder.receive(place, "a message");
    let late = process(outpost(3), 2048, clock());
    dump.copy((reader.id, &reader.section), false, 30);
    dump.copy((ended.id, &ended.section), true, 31);
    dump.copy((late.id, &late.section), false, 32);
    dump.copy((outpost(4), &section(2048)), false, 33);
    let loaded = dump.load();
    let ids: Vec<LogId> = loaded.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, [CORE, reader.id, ended.id]);
    let [core, reader, ended] = [0, 1, 2].map(|at: usize| whole(&loaded[at].1));
    assert_eq!(messages(core), [("sent", 1)]);
    assert_eq!(messages(reader), [("read", 1), ("sent", 1)]);
    assert_eq!(core.ending, Ending::Cut { at: 20 });
    assert_eq!(reader.ending, Ending::Cut { at: 20 });
    assert_eq!(ended.ending, Ending::Unfinalized { torn: None });
    assert_eq!(ended.lines.last().unwrap().line.t, 15);
}

/// An ended process's lines at or after the bound are cut as any other's,
/// and its own copy bounds nothing.
#[test]
fn an_ended_process_loses_only_what_is_past_the_cut() {
    let time = Arc::new(AtomicU64::new(1));
    let read = Arc::clone(&time);
    let ended = process(outpost(1), 2048, move || read.load(Ordering::Relaxed));
    let core = process(CORE, 2048, || 1);
    for us in [5, 9, 10] {
        time.store(us, Ordering::Relaxed);
        ended.recorder.clock(us);
    }
    let mut dump = Dump::new("dump-ended-cut");
    dump.copy((ended.id, &ended.section), true, 3);
    dump.copy((CORE, &core.section), false, 10);
    let loaded = dump.load();
    let log = whole(&loaded[0].1);
    assert_eq!(log.lines.last().unwrap().line.t, 9);
    assert_eq!(log.ending, Ending::Cut { at: 10 });
}

/// Writes clock lines until a checkpoint is due, then a root part naming the
/// registrations' part, then that part; the two lines' numbers.
fn checkpoint(recorder: &Recorder) -> (NonZeroU64, NonZeroU64) {
    let state = || Json::of(&serde_json::json!({"root": 1})).unwrap();
    loop {
        match recorder.checkpoint_due() {
            Checkpoints::Counting(_) => recorder.clock(7),
            Checkpoints::Due(due) => {
                let root = due.write(state(), vec![PartName::Registrations]).unwrap();
                let part = recorder.part(PartName::Registrations, state()).unwrap();
                return (root, part);
            }
            Checkpoints::Never => panic!("no checkpoint will be due"),
        }
    }
}

/// A checkpoint with a part past the cut is not whole: the log starts at the
/// one before it, or at none.
#[test]
fn a_checkpoint_across_the_cut_starts_no_replay() {
    let time = AtomicU64::new(1);
    let core = process(CORE, 1024, move || time.fetch_add(1, Ordering::Relaxed));
    // Enough to wrap the ring.
    for _ in 0..4 {
        checkpoint(&core.recorder);
    }
    let first = checkpoint(&core.recorder);
    let second = checkpoint(&core.recorder);
    let Dumped::FromCheckpoint { log, start, .. } = dumped(&core.section).unwrap() else {
        panic!("a wrapped ring with a whole checkpoint");
    };
    assert_eq!(start, second.0);
    let time_of = |n| log.lines.iter().find(|line| line.n == n).unwrap().line.t;
    let start_at = |bound| {
        let mut dump = Dump::new("dump-checkpoint-cut");
        dump.copy((CORE, &core.section), false, bound);
        let (_, loaded) = dump.load().remove(0);
        match loaded {
            Dumped::FromCheckpoint { start, .. } => Some(start),
            Dumped::NoWholeCheckpoint { .. } => None,
            Dumped::FromStart(_) => panic!("a wrapped ring"),
        }
    };
    assert_eq!(start_at(time_of(second.1) + 1), Some(second.0));
    assert_eq!(start_at(time_of(second.1)), Some(first.0));
    assert_eq!(start_at(time_of(first.1)), None);
}
