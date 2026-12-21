//! The readers' checkpoints (`docs/design/trace.md`, "3. Checkpoints") in
//! a real traced run: Core traced on a small ring and asked whether it is
//! idle, in rounds, each round followed by a dump, until a dump holds a
//! whole checkpoint of the listener's and of an outpost's: its root part
//! and, after it, the part of each worker and of the registrations it
//! names. Every reader's root part followed by a later one is whole, so a
//! reader with no whole checkpoint holds at most its newest root part,
//! whose parts the dump may have copied before they were written. Each
//! ring loads with no error, and the dump replays, each reader from its
//! start, or from its newest usable root part where its ring wrapped, Core
//! from its start point, with no miss and no departure; the checkpoint
//! check and the start-at-each-checkpoint check run over the readers, the
//! last shown failing with the one rule broken on purpose: a message of
//! Core's a reader read before its start point read again. The bytes and
//! the time each reader's checkpoint took are printed: the measurement the
//! trace's design asks of this build that a test can give.

use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use verbatim_control::client::Client;
use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_recording::dump::{DUMP_FILE, DumpRecord, ring_file};
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Checkpoint, Kind, Part, PartName};
use verbatim_recording::load::{Dumped, Folder, Log, load_dump, usable};
use verbatim_scenario_replay::checks::{
    Broken, from_each_checkpoint, items_read_back, reader_points, restored_at_quiet_turns,
};
use verbatim_scenario_replay::{Options, replay_with};

use super::{Guardian, Names, quit};

/// The ring's size: a checkpoint falls due each half of it.
const RING: &str = "1048576";

/// How many times Core is asked whether it is idle between two dumps: few,
/// so that a dump holds a reader's first checkpoints before its ring wraps.
const ROUND: usize = 5;

/// The most rounds before the listener and an outpost must have written a
/// whole checkpoint.
const ROUNDS: usize = 200;

/// A whole checkpoint of a reader's: its root part's number, how many
/// parts it holds, root included, their lines' bytes, and the time from
/// the root part's line to its last part's.
#[derive(Debug)]
struct Whole {
    root: NonZeroU64,
    parts: usize,
    bytes: usize,
    micros: u64,
}

/// `log`'s whole checkpoints, each root part the loader's one decider
/// finds usable, with its named parts after it.
fn wholes(log: &Log) -> Vec<Whole> {
    let mut wholes = Vec::new();
    for (at, line) in log.lines.iter().enumerate() {
        let Kind::Checkpoint(Checkpoint {
            part: Part::Root { parts, .. },
            ..
        }) = &line.line.kind
        else {
            continue;
        };
        if usable(log, line.n).is_err() {
            continue;
        }
        let mut named = parts.clone();
        let mut bytes = line.line.text().expect("a line's text").len();
        let mut last = line.line.t;
        for later in &log.lines[at + 1..] {
            if named.is_empty() {
                break;
            }
            let Kind::Checkpoint(checkpoint) = &later.line.kind else {
                continue;
            };
            if let Some(name) = checkpoint.part.name()
                && let Some(place) = named.iter().position(|named| *named == name)
            {
                named.remove(place);
                bytes += later.line.text().expect("a line's text").len();
                last = later.line.t;
            }
        }
        wholes.push(Whole {
            root: line.n,
            parts: parts.len() + 1,
            bytes,
            micros: last.saturating_sub(line.line.t),
        });
    }
    wholes
}

/// Each root part of `log`, with whether it is whole: each part it names
/// written after it and before the next root part.
fn roots(log: &Log) -> Vec<(NonZeroU64, bool)> {
    let mut roots = Vec::new();
    let mut open: Option<(NonZeroU64, Vec<PartName>)> = None;
    for line in &log.lines {
        let Kind::Checkpoint(checkpoint) = &line.line.kind else {
            continue;
        };
        if let Part::Root { parts, .. } = &checkpoint.part {
            if let Some((root, named)) = open.take() {
                roots.push((root, named.is_empty()));
            }
            open = Some((line.n, parts.clone()));
        } else if let (Some((_, named)), Some(name)) = (&mut open, checkpoint.part.name())
            && let Some(place) = named.iter().position(|named| *named == name)
        {
            named.remove(place);
        }
    }
    roots.extend(open.map(|(root, named)| (root, named.is_empty())));
    roots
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

/// Each section's log in `folder`, every ring loading with no error, with
/// how it replays; a reader launched just before the copy whose ring is
/// unbegun is left out.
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

/// The log a dump's section holds.
const fn log_of(dumped: &Dumped) -> &Log {
    match dumped {
        Dumped::FromStart(log)
        | Dumped::FromCheckpoint { log, .. }
        | Dumped::NoWholeCheckpoint { log, .. } => log,
    }
}

/// Asks Core `ROUND` times whether it is idle.
fn asked(client: &mut Client) {
    for _ in 0..ROUND {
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

/// Every reader of a traced run writes whole checkpoints, which load, and
/// the dump that first holds one of each replays over them, each reader
/// from its start or its newest usable root part, and holds through both
/// checks over the readers.
#[test]
fn each_reader_writes_whole_checkpoints_in_a_traced_run() {
    let mut names = Names::new("reader-checkpoints");
    names.ring = RING;
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    let mut found = None;
    for round in 1..=ROUNDS {
        asked(&mut client);
        let folder = dumped(&mut client);
        let sections = sections(&folder);
        let readers: Vec<_> = sections
            .iter()
            .filter(|(id, _)| matches!(id, LogId::Reader { .. }))
            .map(|(id, loaded)| (*id, wholes(log_of(loaded))))
            .collect();
        let whole = |role: ReaderRole| {
            readers.iter().any(|(id, wholes)| {
                matches!(id, LogId::Reader { role: of, .. } if *of == role) && !wholes.is_empty()
            })
        };
        // The start-at-each-checkpoint check needs a root part after the
        // reader's base: any in a window that holds its start, a second in
        // a wrapped one. Which a dump holds depends on where it falls.
        let logs = sections.iter().map(|(_, loaded)| log_of(loaded).clone());
        let points = reader_points(&Folder {
            logs: logs.collect(),
        });
        let after_base = |role: ReaderRole| {
            points
                .iter()
                .any(|(id, _)| matches!(id, LogId::Reader { role: of, .. } if *of == role))
        };
        if whole(ReaderRole::Listener)
            && whole(ReaderRole::Outpost)
            && after_base(ReaderRole::Listener)
            && after_base(ReaderRole::Outpost)
        {
            eprintln!("after {round} rounds of {ROUND} asks");
            found = Some((sections, readers));
            break;
        }
    }
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let Some((sections, readers)) = found else {
        panic!(
            "no dump held a checkpoint of the listener's and an outpost's to start at after a base"
        );
    };
    for (id, loaded) in &sections {
        if !matches!(id, LogId::Reader { .. }) {
            continue;
        }
        // Only the newest root part's parts may be unwritten at the copy.
        let roots = roots(log_of(loaded));
        if let Some((_, older)) = roots.split_last() {
            for (root, whole) in older {
                assert!(
                    *whole,
                    "{id}'s root part {root} has a later one and is not whole"
                );
            }
        }
    }
    for (id, wholes) in &readers {
        for whole in wholes {
            eprintln!(
                "{id}: root part {}, {} parts, {} bytes, written over {} us",
                whole.root, whole.parts, whole.bytes, whole.micros
            );
            assert!(whole.parts >= 2, "a reader's names its registrations");
        }
    }
    // Each reader from its start or its newest usable root part, Core
    // from its newest usable root part.
    let mut core_from = None;
    let mut logs = Vec::new();
    let mut over = 0;
    for (id, loaded) in sections {
        let core = matches!(id, LogId::Core { .. });
        match loaded {
            Dumped::FromStart(log) => {
                if !core && !wholes(&log).is_empty() {
                    over += 1;
                }
                logs.push(log);
            }
            Dumped::FromCheckpoint { log, start, .. } => {
                if core {
                    core_from = Some(start);
                } else {
                    over += 1;
                    eprintln!("{id}'s ring wrapped: replayed from line {start}");
                }
                logs.push(log);
            }
            Dumped::NoWholeCheckpoint { .. } => {
                assert!(!core, "Core's window replays");
                eprintln!("{id}'s window holds no whole checkpoint");
            }
        }
    }
    assert!(over > 0, "a reader replayed over its checkpoints");
    logs.sort_by_key(|log| log.id);
    let folder = Folder { logs };
    let replayed = replay_with(
        folder.clone(),
        Options {
            core_from,
            ..Options::default()
        },
    )
    .expect("the dump replays");
    assert_eq!(replayed.judge.misses, Vec::<String>::new());
    assert_eq!(replayed.judge.departures, Vec::<String>::new());
    eprintln!(
        "the readers' roots took {} items from their recorded content",
        replayed.readers_from_recorded
    );
    let read = items_read_back(&folder).expect("each item handed a root reads back");
    eprintln!("{read} items read back");
    assert!(read > 0, "a thread handed its root an item");
    let restored = restored_at_quiet_turns(&folder, core_from).expect("the checkpoint check");
    eprintln!("the checkpoint check restored {restored:?}");
    assert!(
        restored.readers > 0,
        "the checkpoint check restored a reader"
    );
    let started = from_each_checkpoint(&folder, core_from, Broken::No)
        .expect("the start-at-each-checkpoint check");
    eprintln!(
        "replayed from the readers' root parts {:?}",
        started.readers
    );
    assert_eq!(started.readers, reader_points(&folder));
    let broken = from_each_checkpoint(&folder, core_from, Broken::Readers);
    assert!(broken.is_err(), "the broken rule went unseen at a reader");
    eprintln!("the broken rule at a reader: {}", broken.unwrap_err());
}
