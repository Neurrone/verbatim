//! The dumps the checkpoint tests replay: Core asked whether it is idle and
//! dumped, in rounds, until a dump holds all that a test's assertions need,
//! which depends on where the dump falls between two checkpoints. The
//! rounds end at a bound, and say what the last dump lacked.

use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use verbatim_control::client::Client;
use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_recording::dump::{DUMP_FILE, DumpRecord, ring_file};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Sent};
use verbatim_recording::load::{Dumped, Folder, Log, load_dump};

/// The ring's size: a checkpoint falls due each half of it.
pub const RING: &str = "1048576";

/// How long the rounds go on before the test fails.
const ROUNDS_FOR: Duration = Duration::from_secs(90);

/// A dump, loaded.
pub struct Loaded {
    /// The logs whose window replays: Core's, and each reader's.
    pub folder: Folder,
    /// The root part the loader starts Core at; none for its start.
    pub core_from: Option<NonZeroU64>,
    /// Each reader's root part the loader starts it at, where its ring
    /// wrapped.
    pub wrapped: Vec<(LogId, NonZeroU64)>,
}

impl Loaded {
    /// Core's log.
    pub fn core(&self) -> &Log {
        core_of(&self.folder).expect("Core's log")
    }
}

/// Core's log in `folder`.
fn core_of(folder: &Folder) -> Option<&Log> {
    let mut logs = folder.logs.iter();
    logs.find(|log| matches!(log.id, LogId::Core { .. }))
}

/// Asks Core `times` times whether it is idle, or until `until`: each asks
/// every reader, so that Core and they hand on, and take, messages of both
/// ways.
fn ask(client: &mut Client, times: usize, until: Instant) {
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
/// `more` times before each next dump, until `lacks` finds nothing a dump lacks: that dump, or what the
/// last one lacked, once the rounds' bound has passed.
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
        let whole = loaded(sections(&dumped(client))).and_then(|loaded| {
            let lacking = in_flight(&loaded.folder).or_else(|| lacks(&loaded));
            lacking.map_or(Ok(loaded), Err)
        });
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

/// A dump's folder, from its reply.
fn dumped(client: &mut Client) -> PathBuf {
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

/// Each section's log in the dump in `folder`, each ring loading with no
/// error. A reader launched just before the copy whose ring is unbegun is
/// left out.
fn sections(folder: &Path) -> Vec<(LogId, Dumped)> {
    let text = std::fs::read(folder.join(DUMP_FILE)).expect("the dump's record");
    let record = DumpRecord::parse(&text).expect("a dump's record");
    let mut sections = Vec::new();
    for section in &record.sections {
        let image = std::fs::read(folder.join(ring_file(section.log))).expect("the ring");
        if !matches!(section.log, LogId::Core { .. }) && image.iter().all(|byte| *byte == 0) {
            continue;
        }
        let loaded = load_dump(section.log, &image).expect("the ring loads");
        sections.push((section.log, loaded));
    }
    sections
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
        folder: Folder { logs },
        core_from,
        wrapped,
    })
}

/// Why `folder` does not yet replay cleanly: a reader read a message Core
/// sent after its own section was copied, since a dump copies Core's before
/// each reader's and the logs are not yet cut at a common window
/// (`docs/design/trace.md`, section 9, "The harness and the end-to-end
/// dump"). Core's log holds no `send` of it, and its last line is older than
/// the read.
fn in_flight(folder: &Folder) -> Option<String> {
    let core = core_of(folder)?;
    let last = core.lines.last()?.line.t;
    for log in &folder.logs {
        for line in &log.lines {
            let Kind::Receive(receive) = &line.line.kind else {
                continue;
            };
            let sent = || {
                core.lines.iter().any(|line| {
                    matches!(&line.line.kind, Kind::Send(Sent::Pipe(at)) if *at == receive.at)
                })
            };
            if log.id != core.id && line.line.t > last && !sent() {
                return Some(format!(
                    "Core's send of the message at place {} that {} read, sent after Core's copy",
                    receive.at.place, log.id
                ));
            }
        }
    }
    None
}
