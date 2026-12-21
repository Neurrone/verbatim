//! The readers' checkpoints (`docs/design/trace.md`, "3. Checkpoints") in a
//! real traced run: Core traced on a small ring and asked whether it is
//! idle, in rounds, each round followed by a dump, until a dump holds all
//! the test asserts over, a whole checkpoint of the listener's and of an
//! outpost's to start at after a base among it: its root part and, after
//! it, the part of each worker and of the registrations it names, and some
//! dump a reader whose ring still holds its start and a checkpoint of its
//! own. Every reader's root part followed by a later one is whole, so a
//! reader with no whole checkpoint holds at most its newest root part,
//! whose parts the dump may have copied before they were written. Each ring
//! loads with no error, and the dump replays, each reader from its start,
//! or from its newest usable root part where its ring wrapped, Core from
//! its start point, with no miss and no departure, as does the dump of the
//! reader whose ring holds its start; the checkpoint check and the
//! start-at-each-checkpoint check run over the readers, the last shown
//! failing with the one rule broken on purpose: a message of Core's a
//! reader read before its start point read again. The bytes and the time
//! each reader's checkpoint took are printed: the measurement the trace's
//! design asks of this build that a test can give.

use std::cell::RefCell;
use std::num::NonZeroU64;

use verbatim_control::client::Client;
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Checkpoint, Kind, Part, PartName, Sent};
use verbatim_recording::load::{Folder, Log, usable};
use verbatim_scenario_replay::checks::{
    Broken, from_each_checkpoint, items_read_back, reader_points, restored_at_quiet_turns,
};
use verbatim_scenario_replay::{Options, ReadersFrom, replay_with};

use super::dumps::{Loaded, RING, until_whole};
use super::{Guardian, Names, quit};

/// How many times Core is asked whether it is idle before the first dump:
/// somewhat fewer than a reader's first checkpoint takes to fall due.
const ASKS: usize = 300;

/// How many times Core is asked again between two dumps.
const ROUND: usize = 10;

/// Each role a reader has.
const ROLES: [ReaderRole; 2] = [ReaderRole::Listener, ReaderRole::Outpost];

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

/// Whether `id` is a reader's log of `role`.
fn is(id: LogId, role: ReaderRole) -> bool {
    matches!(id, LogId::Reader { role: of, .. } if of == role)
}

/// What `loaded` lacks of what the test asserts over: for a reader of each
/// role, a root part to start at after its base, any in a window that holds
/// its start, a second in a wrapped one, one of them where the broken rule
/// shows ([`shows_broken`]); and an item a thread handed its root.
fn lacks(loaded: &Loaded) -> Option<String> {
    let points = reader_points(&loaded.folder);
    for role in ROLES {
        let mut of_role = points.iter().filter(|(id, _)| is(*id, role)).peekable();
        let name = role.name();
        if of_role.peek().is_none() {
            return Some(format!("a root part of the {name}'s after its base"));
        }
        if !of_role.any(|(id, point)| shows_broken(loaded, *id, *point)) {
            return Some(format!(
                "a root part of the {name}'s between a message it read and one it wrote that Core read"
            ));
        }
    }
    match items_read_back(&loaded.folder) {
        Ok(0) => Some("an item a thread of a reader's handed its root".to_owned()),
        Ok(_) => None,
        Err(why) => panic!("an item handed a root does not read back: {why}"),
    }
}

/// Whether the one rule broken at the root part `point` of the reader `id`
/// shows: the reader read a request of Core's before it, which the check has
/// it read and answer again, and wrote after it a message Core read, which
/// the second answer then comes in place of.
fn shows_broken(loaded: &Loaded, id: LogId, point: NonZeroU64) -> bool {
    let mut logs = loaded.folder.logs.iter();
    let Some(log) = logs.find(|log| log.id == id) else {
        return false;
    };
    let asked = log.lines.iter().any(|line| {
        line.n < point
            && matches!(&line.line.kind, Kind::Receive(receive)
                if receive.item.text().starts_with("{\"Ask\""))
    });
    let read = |at| {
        let mut lines = loaded.core().lines.iter();
        lines.any(|line| matches!(&line.line.kind, Kind::Receive(receive) if receive.at == at))
    };
    asked
        && log.lines.iter().any(|line| {
            line.n > point && matches!(&line.line.kind, Kind::Send(Sent::Pipe(at)) if read(*at))
        })
}

/// Whether a reader of `loaded` replays from its start over a whole
/// checkpoint of its own.
fn over_its_checkpoints(loaded: &Loaded) -> bool {
    loaded.folder.logs.iter().any(|log| {
        matches!(log.id, LogId::Reader { .. })
            && loaded.wrapped.iter().all(|(id, _)| *id != log.id)
            && !wholes(log).is_empty()
    })
}

/// `folder` replays with no miss and no departure, each reader from its
/// start or its newest usable root part and Core from `core_from`. Gives
/// how many items the readers' roots took from their recorded content.
fn replays(folder: &Folder, core_from: Option<NonZeroU64>) -> usize {
    let options = Options {
        core_from,
        ..Options::default()
    };
    let replayed = replay_with(folder.clone(), options).expect("the dump replays");
    assert_eq!(replayed.judge.misses, Vec::<String>::new());
    assert_eq!(replayed.judge.departures, Vec::<String>::new());
    replayed.readers_from_recorded
}

/// A reader the replay does not run, asked to start at a line that is no
/// root part, is one miss, its reason, and nothing its log holds is held
/// against it.
fn an_unrun_reader_is_one_miss(folder: &Folder, core_from: Option<NonZeroU64>) {
    let mut logs = folder.logs.iter();
    let listener = logs.find(|log| is(log.id, ReaderRole::Listener));
    let listener = listener.expect("the listener's log").id;
    let options = Options {
        core_from,
        readers_from: ReadersFrom::At(listener, NonZeroU64::MIN),
        ..Options::default()
    };
    let replayed = replay_with(folder.clone(), options).expect("the dump replays");
    let name = listener.to_string();
    let mut of = replayed.judge.misses;
    of.retain(|miss| miss.contains(&name));
    let [why] = of.as_slice() else {
        panic!("the reason alone: {of:?}");
    };
    assert!(why.contains("is not one a replay may start at"), "{why}");
}

/// Every reader of a traced run writes whole checkpoints, which load, and
/// the dump that first holds one of each replays over them, each reader
/// from its start or its newest usable root part, one from its start over
/// its own, and holds through both checks over the readers, the rule broken
/// at each role's shown failing.
#[test]
fn each_reader_writes_whole_checkpoints_in_a_traced_run() {
    let mut names = Names::new("reader-checkpoints");
    names.ring = RING;
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    // The last dump holding a reader that replays from its start over its
    // own checkpoint. The dump that holds the rest may hold none: the
    // desktop's events fill the readers' rings too, and a busy desktop wraps
    // the ring of the first reader to write one before the last does.
    let unwrapped = RefCell::new(None);
    let loaded = until_whole(&mut client, (ASKS, ROUND), |loaded| {
        if over_its_checkpoints(loaded) {
            unwrapped.replace(Some((loaded.folder.clone(), loaded.core_from)));
        }
        let none = || "a reader's whole checkpoint in a ring that holds its start".to_owned();
        lacks(loaded).or_else(|| unwrapped.borrow().is_none().then(none))
    });
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let loaded = loaded.expect("a dump that holds what the checks need");
    for log in &loaded.folder.logs {
        if !matches!(log.id, LogId::Reader { .. }) {
            continue;
        }
        // Only the newest root part's parts may be unwritten at the copy.
        let roots = roots(log);
        if let Some((_, older)) = roots.split_last() {
            for (root, whole) in older {
                assert!(
                    *whole,
                    "{}'s root part {root} has a later one and is not whole",
                    log.id
                );
            }
        }
        for whole in wholes(log) {
            eprintln!(
                "{}: root part {}, {} parts, {} bytes, written over {} us",
                log.id, whole.root, whole.parts, whole.bytes, whole.micros
            );
            assert!(whole.parts >= 2, "a reader's names its registrations");
        }
    }
    // Each reader from its start or its newest usable root part, Core
    // from its newest usable root part.
    let core_from = loaded.core_from;
    let over = over_its_checkpoints(&loaded);
    eprintln!("a reader replayed from its start over its checkpoint in this dump: {over}");
    for (id, start) in &loaded.wrapped {
        eprintln!("{id}'s ring wrapped: replayed from line {start}");
    }
    let folder = loaded.folder;
    let taken = replays(&folder, core_from);
    eprintln!("the readers' roots took {taken} items from their recorded content");
    if !over {
        let (folder, core_from) = unwrapped.take().expect("found only after it");
        replays(&folder, core_from);
    }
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
    for role in ROLES {
        let broken = from_each_checkpoint(&folder, core_from, Broken::Readers(role));
        let Err(seen) = broken else {
            panic!(
                "the broken rule went unseen at a reader of role {}",
                role.name()
            );
        };
        assert!(seen.contains(role.name()), "{seen}");
        eprintln!("the broken rule at the {}: {seen}", role.name());
    }
    an_unrun_reader_is_one_miss(&folder, core_from);
}
