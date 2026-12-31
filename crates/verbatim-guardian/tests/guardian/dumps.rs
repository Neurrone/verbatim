//! The dumps the checkpoint tests replay: Core asked whether it is idle and
//! dumped, in rounds, until a dump holds all that a test's assertions need,
//! which depends on where the dump falls between two checkpoints. The
//! rounds end at a bound, and say what the last dump lacked.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use verbatim_control::client::Client;
use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_recording::dump::{CopyRecord, DUMP_FILE, DumpRecord, ring_file};
use verbatim_recording::ids::LogId;
use verbatim_recording::load::Folder;
use verbatim_scenario_replay::dump::{self, Dump, WhyNotRun};
use verbatim_scenario_replay::judge::Judge;
use verbatim_scenario_replay::parts::{Part, split};

/// Holds that the replay `judge` judged, of `what`, missed nothing and made nothing
/// otherwise than recorded.
#[track_caller]
pub fn assert_exact(judge: &Judge, what: &str) {
    assert_eq!(judge.misses, Vec::<String>::new(), "{what}'s misses");
    assert_eq!(
        judge.departures,
        Vec::<String>::new(),
        "{what}'s departures"
    );
}

/// The section's size, 512 KiB of it the panic slots', which leaves a ring
/// of 256 KiB. A checkpoint falls due each half of the ring, so the smaller
/// it is, the fewer asks reach one and the less there is to replay.
pub const RING: &str = "786432";

/// The sections' sizes for the readers' checkpoints, which leave Core and each
/// reader a ring of 128 KiB. The listener's holds its start, about 50 KiB with no
/// rules, the rules it is told and saves in each root part, and many rounds past
/// its first root part, due at 64 KiB. An outpost writes the least of any process
/// for an ask, about 500 bytes, so its root part takes the most asks to fall due:
/// about 130.
pub const READERS_RINGS: &str = "655360,655360";

/// How long the rounds go on before the test fails: about five times the
/// second or two they take, and short enough that the test's checks after
/// them end within its limit (`desktop.rs`).
const ROUNDS_FOR: Duration = Duration::from_secs(5);

/// A dump, loaded by the replay's one loader of dumps.
pub type Loaded = Dump;

/// Asks Core `times` times whether it is idle, or until `until`: each asks
/// every reader, so that Core and they hand on, and take, messages of both
/// ways.
pub fn ask(client: &mut Client, times: usize, until: Instant) {
    for _ in 0..times {
        if Instant::now() >= until {
            return;
        }
        let frame = client
            .request(Request::AwaitIdle {
                after_input: None,
                timeout_us: 5_000_000,
            })
            .expect("the reply");
        assert!(
            matches!(
                frame,
                Frame::Reply {
                    payload: ReplyPayload::Idle | ReplyPayload::NotIdle(_),
                    ..
                }
            ),
            "{frame:?}"
        );
    }
}

/// Asks Core `first` times whether it is idle, then dumps it, and asks it
/// `more` times before each next dump, until `lacks` finds nothing a dump
/// lacks: that dump, or what the last one lacked, once the rounds' bound has
/// passed.
pub fn until_whole(
    client: &mut Client,
    (first, more): (usize, usize),
    lacks: impl Fn(&Loaded) -> Option<String>,
) -> Result<Loaded, String> {
    let started = Instant::now();
    let until = started + ROUNDS_FOR;
    ask(client, first, until);
    let mut rounds = 0;
    loop {
        rounds += 1;
        let whole = read(&dump(client)).and_then(|loaded| lacks(&loaded).map_or(Ok(loaded), Err));
        let lacking = match whole {
            Ok(loaded) => {
                eprintln!("the dump of round {rounds}, {:?} in", started.elapsed());
                return Ok(loaded);
            }
            Err(lacking) => lacking,
        };
        if Instant::now() >= until {
            return Err(format!(
                "after {first} asks and {rounds} rounds of {more} in {:?}, the last dump lacked {lacking}",
                started.elapsed()
            ));
        }
        ask(client, more, until);
    }
}

/// Asks Core for a dump, and gives its folder.
pub fn dump(client: &mut Client) -> PathBuf {
    let frame = client.request(Request::DumpRecorder).expect("the reply");
    let Frame::Reply {
        payload: ReplyPayload::DumpRecorder { path },
        ..
    } = frame
    else {
        panic!("a dump's folder: {frame:?}");
    };
    PathBuf::from(path)
}

/// The dump in `folder`, loaded, whose logs replay.
pub fn load(folder: &Path) -> Loaded {
    read(folder).expect("a dump that replays")
}

/// The dump in `folder`, loaded, or why not: a section not copied or that
/// does not load is a fault of the run these tests make, which the loader
/// lists and goes on past.
fn read(folder: &Path) -> Result<Loaded, String> {
    let loaded = dump::load(folder)?;
    let faulty = loaded
        .not_run
        .iter()
        .find(|reader| reader.why != WhyNotRun::NoWholeCheckpoint);
    match faulty {
        Some(reader) => Err(reader.to_string()),
        None => Ok(loaded),
    }
}

/// `loaded`, whose rings hold their processes' starts, each log cut at `at`, on
/// the run's clock: what a dump whose copies ended there holds, and what each
/// process that stopped there leaves. A log with no line before it is left out.
pub fn cut(loaded: &Loaded, at: u64) -> Loaded {
    assert_eq!(loaded.core_from, None, "the ring holds Core's start");
    assert!(
        loaded.wrapped.is_empty(),
        "the rings hold the readers' starts"
    );
    let logs = loaded.part.logs().cloned().filter_map(|mut log| {
        log.lines.retain(|line| line.line.t < at);
        (!log.lines.is_empty()).then_some(log)
    });
    let folder = Folder {
        logs: logs.collect(),
    };
    let parts = split(folder).expect("one Core's logs").parts;
    let [part] = <[Part; 1]>::try_from(parts).expect("one Core");
    Loaded {
        part,
        core_from: None,
        wrapped: Vec::new(),
        not_run: Vec::new(),
        passed_over: Vec::new(),
    }
}

/// A dump whose thread was slow between its copies: a folder `name` beside the
/// two, holding the sections of `first` whose logs `of_first` names, and those
/// of `second`, taken later, for the rest.
pub fn mixed(first: &Path, second: &Path, name: &str, of_first: impl Fn(LogId) -> bool) -> PathBuf {
    let folder = first.with_file_name(name);
    std::fs::create_dir(&folder).expect("the mixed dump's folder");
    let mut record = DumpRecord {
        sections: Vec::new(),
    };
    for (from, wanted) in [(first, true), (second, false)] {
        let text = std::fs::read(from.join(DUMP_FILE)).expect("the dump's record");
        for section in DumpRecord::parse(&text).expect("a dump's record").sections {
            if of_first(section.log) == wanted {
                let ring = ring_file(section.log);
                std::fs::copy(from.join(&ring), folder.join(&ring)).expect("the ring");
                record.sections.push(section);
            }
        }
    }
    let text = serde_json::to_vec(&record).expect("a dump's record");
    std::fs::write(folder.join(DUMP_FILE), text).expect("the dump's record");
    folder
}

/// Makes `reader`'s section of the dump in `folder` one that was not copied,
/// or, when `damaged`, one whose ring's file lost its last bytes.
pub fn spoil(folder: &Path, reader: LogId, damaged: bool) {
    let ring = folder.join(ring_file(reader));
    if damaged {
        let mut image = std::fs::read(&ring).expect("the reader's ring");
        image.truncate(image.len() - 3);
        std::fs::write(&ring, image).expect("the reader's ring");
        return;
    }
    std::fs::remove_file(&ring).expect("the reader's ring");
    let path = folder.join(DUMP_FILE);
    let text = std::fs::read(&path).expect("the dump's record");
    let mut record = DumpRecord::parse(&text).expect("a dump's record");
    let mut sections = record.sections.iter_mut();
    let section = sections.find(|section| section.log == reader);
    section.expect("the reader's section").copy = CopyRecord::Failed {
        why: "spoiled by the test".to_owned(),
    };
    let text = serde_json::to_vec(&record).expect("a dump's record");
    std::fs::write(&path, text).expect("the dump's record");
}
