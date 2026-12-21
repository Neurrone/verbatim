//! Core and the readers replayed from their checkpoints
//! (`docs/design/trace.md`, "Start points and the one rule", "5. Load and
//! replay"), over a dump of a real run: Core traced on a small ring, asked
//! whether it is idle until it has written several root parts and its ring
//! has wrapped, then dumped until a dump's window holds two root parts a
//! replay may start at.
//! The loader starts Core, and each reader whose ring wrapped, at its
//! newest usable root part; the replay from them, the checkpoint check and
//! the start-at-each-checkpoint check run over the dump, the last shown
//! failing with the one rule broken on purpose: a request Core took
//! before its start point delivered again.

use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use verbatim_control::client::Client;
use verbatim_recording::line::{Kind, Take};
use verbatim_recording::load::start_points;
use verbatim_scenario_replay::checks::{
    Side, breaks, broken, from_each_checkpoint, restored_at_quiet_turns,
};
use verbatim_scenario_replay::{Options, replay_with};

use super::dumps::{Loaded, RING, ask, now, until_whole};
use super::{Guardian, Names, quit};

/// How many times Core is asked whether it is idle before the first dump,
/// which wraps its ring.
const ASKS: usize = 600;

/// How many times Core is asked again between two dumps: a third of its
/// window's worth, at about 3,600 bytes each.
const MORE: usize = 100;

/// What `loaded` lacks of what the test asserts over: Core's window wrapped,
/// two root parts in it that a replay may start at, since the last check
/// replays from each after the oldest, and one of those with a request
/// before it that shows when it is delivered again.
fn lacks(loaded: &Loaded) -> Option<String> {
    if loaded.core_from.is_none() {
        return Some("a wrapped ring of Core's".to_owned());
    }
    let usable = start_points(loaded.core()).len();
    if usable < 2 {
        return Some(format!(
            "a second root part of Core's a replay may start at, holding {usable}"
        ));
    }
    breaks(&loaded.part, oldest(loaded), Side::Core)
        .is_empty()
        .then(|| "a root part of Core's after the oldest, between an idle it was asked and an ask of its a reader read".to_owned())
}

/// The oldest root part Core may be replayed from in `loaded`: the checks'
/// base.
fn oldest(loaded: &Loaded) -> Option<NonZeroU64> {
    start_points(loaded.core()).first().copied()
}

/// Core, asked `ASKS` times whether it is idle on a small ring, then
/// dumped, and asked again, until its window holds two root parts: the
/// window starts at a root part, replays from it with no miss and no
/// departure, holds through the checkpoint check, which restores Core,
/// and replays alike from each later root part; delivering a request Core
/// took before its start point again fails the last.
#[test]
fn core_replays_from_each_of_its_checkpoints_in_a_dump() {
    let mut names = Names::new("checkpoints");
    names.ring = RING;
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    // Root parts fall due half a window apart and are written at a later
    // quiet turn, so how many a window holds depends on where the dump
    // falls.
    let loaded = until_whole(&mut client, (ASKS, MORE), lacks);
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let loaded = loaded.expect("a dump that holds what the checks need");
    let points = start_points(loaded.core());
    let (start, base) = (loaded.core_from, oldest(&loaded));
    eprintln!(
        "Core's window: {} lines, usable root parts {points:?}, starting at {start:?}; {} logs",
        loaded.core().lines.len(),
        loaded.part.logs().count()
    );
    for (log, at) in &loaded.wrapped {
        eprintln!("{log}'s ring wrapped: replayed from line {at}");
    }
    let part = loaded.part;
    let replayed = replay_with(
        part.clone(),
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
    let from_base = replay_with(
        part.clone(),
        Options {
            core_from: base,
            ..Options::default()
        },
    )
    .expect("the dump replays from the oldest root part");
    assert_eq!(from_base.judge.misses, Vec::<String>::new());
    let restored = restored_at_quiet_turns(&part, base).expect("the checkpoint check");
    eprintln!("the checkpoint check restored {restored:?}");
    assert!(restored.core > 0, "the checkpoint check restored Core");
    let points = from_each_checkpoint(&part, base).expect("the start-at-each-checkpoint check");
    eprintln!("replayed from root parts {points:?} after {base:?}");
    assert!(!points.core.is_empty(), "a root part after the oldest");
    let breaks = breaks(&part, base, Side::Core);
    let seen = broken(&part, base, &breaks).expect("each broken rule is seen");
    assert!(!seen.is_empty(), "the rule was broken nowhere");
    eprintln!("the broken rule: {seen:?}");
}

/// How many times Core is asked before each dump, one ask on another: well
/// under its window's worth, so that a silence's end falls in some window.
const BUSY: usize = 200;

/// How many steps of Core's own timer a dump must hold after its start
/// point: a silence's end steps one for each reader it pings.
const DUES: usize = 2;

/// The root part Core is replayed from over its silences: the oldest one,
/// where the window lost Core's start, or none for its start.
fn over_silences_from(loaded: &Loaded) -> Option<NonZeroU64> {
    let points = start_points(loaded.core());
    loaded.core_from.and_then(|_| points.first().copied())
}

/// Core, whose silences end as it is asked whether it is idle, replays with
/// no miss and no departure over its own timer's steps: the replay makes
/// each clock read of Core's thread once, in order.
#[test]
fn core_replays_over_its_silences() {
    let names = Names::new("silences");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    let loaded = until_whole(&mut client, (BUSY, BUSY), |loaded| {
        let from = over_silences_from(loaded);
        let mut dues = 0;
        for line in &loaded.core().lines {
            dues += usize::from(
                Some(line.n) >= from && matches!(line.line.kind, Kind::Take(Take::Timer)),
            );
        }
        (dues < DUES).then(|| {
            format!("{DUES} steps of Core's timer after where it is replayed from, holding {dues}")
        })
    });
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let loaded = loaded.expect("a dump holding the timer's steps");
    let core_from = over_silences_from(&loaded);
    let replayed = replay_with(
        loaded.part,
        Options {
            core_from,
            ..Options::default()
        },
    )
    .expect("the dump replays");
    assert_eq!(replayed.judge.misses, Vec::<String>::new());
    assert_eq!(replayed.judge.departures, Vec::<String>::new());
}

/// How many dumps with a message across the cut are looked for, dumps taken
/// one on another, and how long for: Core pings a silent reader every few
/// seconds, and a dump copies its sections over a tenth of one.
const CROSSED: usize = 2;
const DUMPS_FOR: Duration = Duration::from_secs(60);

/// Every dump taken while another client keeps Core asking its readers and
/// taking their answers replays with no miss and no departure, those that
/// cut a message Core sent after its own copy among them, none skipped.
#[test]
fn a_dump_taken_as_core_works_replays() {
    let names = Names::new("busy-dumps");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let connect = || Client::connect_pipe_named(&names.control).expect("Core's control pipe");
    let (mut client, mut busy) = (connect(), connect());
    let asking = AtomicBool::new(true);
    let until = Instant::now() + DUMPS_FOR;
    let dumps = std::thread::scope(|scope| {
        scope.spawn(|| {
            while asking.load(Ordering::Relaxed) && Instant::now() < until {
                ask(&mut busy, 1, until);
            }
        });
        let mut dumps = Vec::new();
        let mut crossed = 0;
        while crossed < CROSSED && Instant::now() < until {
            dumps.push(now(&mut client));
            crossed += dumps.last().map_or(0, |(_, crossed)| usize::from(*crossed));
        }
        asking.store(false, Ordering::Relaxed);
        dumps
    });
    quit(&names);
    assert_eq!(guardian.exited(), 0);
    let crossed = dumps.iter().filter(|(_, crossed)| *crossed).count();
    let taken = dumps.len();
    eprintln!("{crossed} of {taken} dumps were taken with a message across the cut");
    let mut found = Vec::new();
    for (at, (loaded, crossed)) in dumps.into_iter().enumerate() {
        let loaded = loaded.expect("a dump that replays");
        let options = Options {
            core_from: loaded.core_from,
            ..Options::default()
        };
        let judge = replay_with(loaded.part, options)
            .expect("the dump replays")
            .judge;
        if !judge.misses.is_empty() || !judge.departures.is_empty() {
            found.push((at, crossed, judge));
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    assert_eq!(
        crossed, CROSSED,
        "dumps taken with a message across their cut"
    );
}
