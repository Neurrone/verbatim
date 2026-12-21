//! The dumps the checkpoint tests replay: Core asked whether it is idle and
//! dumped, in rounds, until a dump holds all that a test's assertions need,
//! which depends on where the dump falls between two checkpoints. The
//! rounds end at a bound, and say what the last dump lacked.

use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use verbatim_control::client::Client;
use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_recording::dump::{CopyRecord, DUMP_FILE, DumpRecord, ring_file};
use verbatim_recording::ids::LogId;
use verbatim_recording::load::{Dumped, Folder, Log, Section, load_dump_folder};
use verbatim_scenario_replay::parts::{Part, split};

/// The section's size, 512 KiB of it the panic slots', which leaves a ring
/// of 256 KiB. A checkpoint falls due each half of the ring, so the smaller
/// it is, the fewer asks reach one and the less there is to replay.
pub const RING: &str = "786432";

/// How long the rounds go on before the test fails: about five times the
/// second or two they take, and short enough that the test's checks after
/// them end within its limit (`desktop.rs`).
const ROUNDS_FOR: Duration = Duration::from_secs(5);

/// A dump, loaded.
pub struct Loaded {
    /// The logs whose window replays: Core's, and each reader's.
    pub part: Part,
    /// The root part the loader starts Core at; none for its start.
    pub core_from: Option<NonZeroU64>,
    /// Each reader's root part the loader starts it at, where its ring
    /// wrapped.
    pub wrapped: Vec<(LogId, NonZeroU64)>,
}

impl Loaded {
    /// Core's log.
    pub fn core(&self) -> &Log {
        self.part.core()
    }
}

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
        let whole =
            loaded(dumped(client)).and_then(|loaded| lacks(&loaded).map_or(Ok(loaded), Err));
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

/// Asks Core for a dump, and gives its sections, each ring loading with no
/// error, cut at the dump's common window.
fn dumped(client: &mut Client) -> Vec<(LogId, Dumped)> {
    sections(&dump(client))
}

/// The logs of the dump in `folder`: every section was copied and its ring
/// loaded, but where its process had written nothing before the cut.
fn sections(folder: &Path) -> Vec<(LogId, Dumped)> {
    let sections = load_dump_folder(folder).expect("the dump's record reads");
    let logs = sections
        .into_iter()
        .filter_map(|(id, section)| match section {
            Section::Loaded(dumped) => Some((id, *dumped)),
            Section::NotBegun | Section::NothingBeforeCut => None,
            Section::Rejected(_) | Section::NotCopied(_) => panic!("{id}: {section:?}"),
        });
    logs.collect()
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
    loaded(sections(folder)).expect("a dump that replays")
}

/// Cuts the dump in `folder` at `at`, on the run's clock, a time before the
/// one it was cut at: the bound of each live section, in its record. Its
/// logs then hold what a dump whose copies began at `at` holds.
pub fn cut(folder: &Path, at: u64) {
    let path = folder.join(DUMP_FILE);
    let text = std::fs::read(&path).expect("the dump's record");
    let mut record = DumpRecord::parse(&text).expect("a dump's record");
    for section in &mut record.sections {
        if let CopyRecord::Copied { clock_us, .. } = &mut section.copy {
            *clock_us = at;
        }
    }
    let text = serde_json::to_vec(&record).expect("a dump's record");
    std::fs::write(&path, text).expect("the dump's record");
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

/// The one part a dump's logs are: its Core's, with its readers'.
fn one_part(folder: Folder) -> Part {
    let split = split(folder).expect("a dump splits by its Core");
    assert_eq!(split.coreless, [], "a dump holds one Core's readers");
    let [part] = <[Part; 1]>::try_from(split.parts).expect("a dump holds one Core");
    part
}

/// A dump's `sections`, without each reader whose window holds no whole
/// checkpoint, which has no start point.
///
/// # Errors
///
/// Core's window holds no root part a replay may start at.
fn loaded(sections: Vec<(LogId, Dumped)>) -> Result<Loaded, String> {
    let (mut core_from, mut wrapped, mut logs) = (None, Vec::new(), Vec::new());
    for (id, dumped) in sections {
        let core = matches!(id, LogId::Core { .. });
        match dumped {
            Dumped::FromStart(log) => logs.push(log),
            Dumped::FromCheckpoint { log, start, .. } => {
                if core {
                    core_from = Some(start);
                } else {
                    wrapped.push((id, start));
                }
                logs.push(log);
            }
            Dumped::NoWholeCheckpoint { .. } if core => {
                return Err("a root part of Core's a replay may start at".to_owned());
            }
            Dumped::NoWholeCheckpoint { .. } => {}
        }
    }
    logs.sort_by_key(|log| log.id);
    Ok(Loaded {
        part: one_part(Folder { logs }),
        core_from,
        wrapped,
    })
}
