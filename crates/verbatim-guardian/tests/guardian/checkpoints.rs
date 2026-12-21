//! Core replayed from its checkpoints (`docs/design/trace.md`, "Start
//! points and the one rule", "5. Load and replay"), over a dump of a real
//! run: Core traced on a small ring, asked whether it is idle until it has
//! written several root parts and its ring has wrapped, then dumped until
//! a dump's window holds two root parts. The loader starts Core at its
//! newest usable root part; the replay from it, the checkpoint check and
//! the start-at-each-checkpoint check run over the dump, the last shown
//! failing with the one rule broken on purpose: a hand-off Core took
//! before its start point delivered again.

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::time::Duration;

use verbatim_control::client::Client;
use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_recording::dump::{DUMP_FILE, DumpRecord, ring_file};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Checkpoint, Kind, Part, Take};
use verbatim_recording::load::{Dumped, Folder, Log, load_dump, start_points};
use verbatim_scenario_replay::checks::{from_each_checkpoint, restored_at_quiet_turns};
use verbatim_scenario_replay::{Options, replay_with};

use super::{Guardian, Names, quit};

/// The ring's size: a root part falls due each half of it.
const RING: &str = "1048576";

/// How many times Core is asked whether it is idle: each asks every
/// reader, so that Core takes their answers, hand-offs of both kinds.
const ASKS: usize = 600;

/// How many times Core is asked again between two dumps: a third of its
/// window's worth, at about 3,600 bytes each.
const MORE: usize = 100;

/// The dumps asked for, at most, until Core's ring has wrapped and its
/// window holds two root parts.
const DUMPS: usize = 10;

/// Asks Core `times` whether it is idle.
fn ask(client: &mut Client, times: usize) {
    for _ in 0..times {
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

/// Asks Core for a dump, and its folder.
fn dump(client: &mut Client) -> PathBuf {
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

/// The dump's processes whose window replays: Core's, from where the
/// loader starts it, and each reader whose ring holds its start; with
/// Core's start point, and how many of its root parts the window holds.
fn loaded(folder: &Path) -> (Folder, Option<NonZeroU64>, usize) {
    let text = std::fs::read(folder.join(DUMP_FILE)).expect("the dump's record");
    let record = DumpRecord::parse(&text).expect("a dump's record");
    let mut logs: Vec<Log> = Vec::new();
    let mut start = None;
    let mut parts = 0;
    for section in &record.sections {
        let image = std::fs::read(folder.join(ring_file(section.log))).expect("the ring");
        let core = matches!(section.log, LogId::Core { .. });
        // A reader launched just before the copy may not have begun its
        // ring: its image is all zeros.
        if !core && image.iter().all(|byte| *byte == 0) {
            eprintln!("{}'s ring is unbegun: {section:?}", section.log);
            continue;
        }
        let dumped = load_dump(section.log, &image).expect("the ring loads");
        let log = match dumped {
            Dumped::FromStart(log) => log,
            Dumped::FromCheckpoint { log, start: at, .. } if core => {
                start = Some(at);
                log
            }
            // A reader whose ring wrapped is not replayed until the
            // readers replay from a start point.
            Dumped::FromCheckpoint { .. } => {
                eprintln!("{}'s ring wrapped: not replayed", section.log);
                continue;
            }
            Dumped::NoWholeCheckpoint { log, .. } => {
                assert!(!core, "Core's window holds no usable root part");
                let _ = log;
                continue;
            }
        };
        if core {
            parts = log
                .lines
                .iter()
                .filter(|line| {
                    matches!(
                        line.line.kind,
                        Kind::Checkpoint(Checkpoint {
                            part: Part::Root { .. },
                            ..
                        })
                    )
                })
                .count();
        }
        logs.push(log);
    }
    logs.sort_by_key(|log| log.id);
    (Folder { logs }, start, parts)
}

/// Core, asked `ASKS` times whether it is idle on a small ring, then
/// dumped, and asked again, until its window holds two root parts: the
/// window starts at a root part, replays from it with no miss and no
/// departure, holds through the checkpoint check, which restores Core,
/// and replays alike from each later root part; delivering a hand-off
/// taken before Core's start point again fails the last.
#[test]
fn core_replays_from_each_of_its_checkpoints_in_a_dump() {
    let mut names = Names::new("checkpoints");
    names.ring = RING;
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    ask(&mut client, ASKS);
    // Root parts fall due half a window apart and are written at a later
    // quiet turn, so whether a window holds two depends on where the dump
    // falls, and one held only one. Core is asked again until one holds
    // two, each round under half a window's worth. How many bytes an ask
    // takes depends on how many readers have started, so whether the ring
    // has wrapped is read from the dump too, never from the asks made.
    let mut dumped = None;
    for _ in 0..DUMPS {
        let window = loaded(&dump(&mut client));
        if window.2 >= 2 && window.1.is_some() {
            dumped = Some(window);
            break;
        }
        eprintln!(
            "Core's window holds {} root parts, starting at {:?}; asking again",
            window.2, window.1
        );
        ask(&mut client, MORE);
    }
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let (folder, start, parts) = dumped.expect("a dump whose window holds two root parts");
    eprintln!(
        "Core's window: {} lines, {parts} root parts, starting at {start:?}; {} logs",
        folder
            .logs
            .iter()
            .find(|log| matches!(log.id, LogId::Core { .. }))
            .map_or(0, |log| log.lines.len()),
        folder.logs.len()
    );
    assert!(
        start.is_some(),
        "Core's ring wrapped and starts at a root part"
    );
    let replayed = replay_with(
        folder.clone(),
        Options {
            core_from: start,
            ..Options::default()
        },
    )
    .expect("the dump replays");
    assert_eq!(replayed.judge.misses, Vec::<String>::new());
    assert_eq!(replayed.judge.departures, Vec::<String>::new());
    // The checks start from the oldest root part the window holds, and
    // replay from each later one.
    let core = folder
        .logs
        .iter()
        .find(|log| matches!(log.id, LogId::Core { .. }));
    let base = core.and_then(|core| start_points(core).first().copied());
    let from_base = replay_with(
        folder.clone(),
        Options {
            core_from: base,
            ..Options::default()
        },
    )
    .expect("the dump replays from the oldest root part");
    assert_eq!(from_base.judge.misses, Vec::<String>::new());
    let restored = restored_at_quiet_turns(&folder, base).expect("the checkpoint check");
    eprintln!("the checkpoint check restored Core {restored} times");
    assert!(restored > 0, "the checkpoint check restored Core");
    let points =
        from_each_checkpoint(&folder, base, false).expect("the start-at-each-checkpoint check");
    eprintln!("replayed from root parts {points:?} after {base:?}");
    assert!(!points.is_empty(), "a root part after the oldest");
    let broken = from_each_checkpoint(&folder, base, true);
    assert!(broken.is_err(), "the broken rule went unseen");
    eprintln!("the broken rule: {}", broken.unwrap_err());
}

/// How many times Core is asked between two dumps, one ask on another, so
/// that a silence's end most often falls as a message comes; fewer than its
/// window holds.
const BUSY: usize = 900;

/// How long Core is left alone after them, so that one also ends a wait.
const ALONE: Duration = Duration::from_millis(100);

/// The dumps asked for, at most, until one holds the steps looked for.
const SILENCE_DUMPS: usize = 60;

/// How many steps of Core's own timer `core` holds from line `from` on, and
/// how many messages it took in the wake whose check stepped it, with no clock read of their
/// own before their `take`.
fn dues(core: &Log, from: Option<NonZeroU64>) -> (usize, usize) {
    let thread = core
        .lines
        .iter()
        .find(|line| matches!(line.line.kind, Kind::Due(_)))
        .map(|line| line.line.th);
    let own: Vec<_> = core
        .lines
        .iter()
        .filter(|line| Some(line.line.th) == thread && Some(line.n) >= from)
        .collect();
    let received: BTreeSet<_> = core
        .lines
        .iter()
        .filter(|line| matches!(line.line.kind, Kind::Receive(_)))
        .map(|line| line.n)
        .collect();
    let stepped = own
        .iter()
        .filter(|line| matches!(line.line.kind, Kind::Due(_)))
        .count();
    let met = own
        .windows(2)
        .filter(|pair| {
            !matches!(pair[0].line.kind, Kind::Clock(_))
                && matches!(&pair[1].line.kind, Kind::Take(Take::Line(sent)) if received.contains(sent))
        })
        .count();
    (stepped, met)
}

/// Core's log in the dump at `folder`, with the oldest root part a replay
/// may start at when its window lost Core's start.
fn core_of(folder: &Path) -> (Log, Option<NonZeroU64>) {
    let text = std::fs::read(folder.join(DUMP_FILE)).expect("the dump's record");
    let record = DumpRecord::parse(&text).expect("a dump's record");
    let id = record
        .sections
        .iter()
        .map(|section| section.log)
        .find(|id| matches!(id, LogId::Core { .. }))
        .expect("Core's section");
    let image = std::fs::read(folder.join(ring_file(id))).expect("the ring");
    match load_dump(id, &image).expect("the ring loads") {
        Dumped::FromStart(log) => (log, None),
        Dumped::FromCheckpoint { log, .. } => {
            let from = start_points(&log).first().copied();
            (log, from)
        }
        Dumped::NoWholeCheckpoint { .. } => panic!("Core's window holds no usable root part"),
    }
}

/// Core, whose silences end as it is asked whether it is idle and as it is
/// left alone, replays with no miss and no departure over its own timer's
/// steps, one of them made by the check of a message that came as it fell
/// due: the replay makes each clock read of Core's thread once, in order.
#[test]
fn core_replays_over_its_silences() {
    let names = Names::new("silences");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    let mut dumped = None;
    for _ in 0..SILENCE_DUMPS {
        ask(&mut client, BUSY);
        std::thread::sleep(ALONE);
        let folder = dump(&mut client);
        // The rest of a dump is loaded only when Core's log serves.
        let (core, from) = core_of(&folder);
        let (stepped, met) = dues(&core, from);
        if met > 0 && stepped > met {
            eprintln!("Core's timer stepped {stepped} times, {met} with a message");
            dumped = Some((loaded(&folder).0, from));
            break;
        }
    }
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let (folder, core_from) = dumped.expect("a dump holding the timer's steps");
    let replayed = replay_with(
        folder,
        Options {
            core_from,
            ..Options::default()
        },
    )
    .expect("the dump replays");
    assert_eq!(replayed.judge.misses, Vec::<String>::new());
    assert_eq!(replayed.judge.departures, Vec::<String>::new());
}
