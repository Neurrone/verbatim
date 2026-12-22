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
//! failing with the one rule broken on purpose: a request of Core's a
//! reader read before its start point read again. The bytes and the time
//! each reader's checkpoint took are printed: the measurement the trace's
//! design asks of this build that a test can give.

use std::cell::RefCell;
use std::num::NonZeroU64;

use verbatim_control::client::Client;
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Checkpoint, Kind, Part, PartName};
use verbatim_recording::load::{Log, usable};
use verbatim_scenario_replay::checks::{Base, Side, breaks, items_read_back, reader_points};
use verbatim_scenario_replay::parts;
use verbatim_scenario_replay::{Options, ReadersFrom, replay_with};

use super::dumps::{Loaded, RING, until_whole};
use super::removed::each_form_is_missed;
use super::{Guardian, Names};

/// How many times Core is asked whether it is idle before the first dump:
/// somewhat fewer than a reader's first checkpoint takes to fall due.
const ASKS: usize = 150;

/// How many times Core is asked again between two dumps.
const ROUND: usize = 25;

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
/// shows ([`breaks`]); and an item a thread handed its root.
fn lacks(loaded: &Loaded) -> Option<String> {
    let points = reader_points(&loaded.part);
    for role in ROLES {
        let name = role.name();
        if !points.iter().any(|(id, _)| is(*id, role)) {
            return Some(format!("a root part of the {name}'s after its base"));
        }
        if breaks(&loaded.part, loaded.core_from, Side::Readers(role)).is_empty() {
            return Some(format!(
                "a root part of the {name}'s between two barriers it answered to Core"
            ));
        }
    }
    match items_read_back(&loaded.part) {
        Ok(0) => Some("an item a thread of a reader's handed its root".to_owned()),
        Ok(_) => None,
        Err(why) => panic!("an item handed a root does not read back: {why}"),
    }
}

/// Whether a reader of `loaded` replays from its start over a whole
/// checkpoint of its own.
fn over_its_checkpoints(loaded: &Loaded) -> bool {
    loaded.part.logs().any(|log| {
        matches!(log.id, LogId::Reader { .. })
            && loaded.wrapped.iter().all(|(id, _)| *id != log.id)
            && !wholes(log).is_empty()
    })
}

/// `part` replays with no miss and no departure, each reader from its
/// start or its newest usable root part and Core from `core_from`. Gives
/// how many items the readers' roots took from their recorded content.
fn replays(part: &parts::Part, core_from: Option<NonZeroU64>) -> usize {
    let options = Options {
        core_from,
        ..Options::default()
    };
    let replayed = replay_with(part.clone(), options).expect("the dump replays");
    assert_eq!(replayed.judge.misses, Vec::<String>::new());
    assert_eq!(replayed.judge.departures, Vec::<String>::new());
    replayed.readers_from_recorded
}

/// A reader the replay does not run, asked to start at a line that is no
/// root part, is one miss, its reason, and nothing its log holds is held
/// against it.
fn an_unrun_reader_is_one_miss(part: &parts::Part, core_from: Option<NonZeroU64>) {
    let mut logs = part.logs();
    let listener = logs.find(|log| is(log.id, ReaderRole::Listener));
    let listener = listener.expect("the listener's log").id;
    let options = Options {
        core_from,
        readers_from: ReadersFrom::At(listener, NonZeroU64::MIN),
        ..Options::default()
    };
    let replayed = replay_with(part.clone(), options).expect("the dump replays");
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
    on_own_desktop!();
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
            unwrapped.replace(Some((loaded.part.clone(), loaded.core_from)));
        }
        let none = || "a reader's whole checkpoint in a ring that holds its start".to_owned();
        lacks(loaded).or_else(|| unwrapped.borrow().is_none().then(none))
    });
    guardian.end(&names);
    let loaded = loaded.expect("a dump that holds what the checks need");
    for log in loaded.part.logs() {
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
    let part = loaded.part;
    let taken = replays(&part, core_from);
    eprintln!("the readers' roots took {taken} items from their recorded content");
    let whole = unwrapped.take().expect("found only after it");
    if !over {
        replays(&whole.0, whole.1);
    }
    each_form_is_missed(&whole.0, whole.1);
    let read = items_read_back(&part).expect("each item handed a root reads back");
    eprintln!("{read} items read back");
    assert!(read > 0, "a thread handed its root an item");
    let base = Base::of(&part, core_from).expect("the dump replays from its base");
    let restored = base
        .restored_at_quiet_turns()
        .expect("the checkpoint check");
    eprintln!("the checkpoint check restored {restored:?}");
    assert!(
        restored.readers > 0,
        "the checkpoint check restored a reader"
    );
    let started = base
        .replay_from_each_checkpoint()
        .expect("the start-at-each-checkpoint check");
    eprintln!(
        "replayed from the readers' root parts {:?}",
        started.readers
    );
    assert_eq!(started.readers, reader_points(&part));
    for role in ROLES {
        let breaks = breaks(&part, core_from, Side::Readers(role));
        let seen = base.broken(&breaks).expect("each broken rule is seen");
        assert!(!seen.is_empty(), "no {}'s rule was broken", role.name());
        for seen in seen {
            assert!(seen.contains(role.name()), "{seen}");
            eprintln!("the broken rule at the {}: {seen}", role.name());
        }
    }
    an_unrun_reader_is_one_miss(&part, core_from);
}
