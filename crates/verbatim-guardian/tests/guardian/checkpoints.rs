//! Core and the readers replayed from their checkpoints
//! (`books/dev/src/explanation/design/dumps.md`, "Start points and the one rule"
//! and "Replaying a dump"), over a dump of a real run: Core traced on a small
//! ring, asked whether it is idle until it has written several root parts and
//! its ring has wrapped, then dumped until a dump's window holds two root parts
//! a replay may start at. The loader starts Core, and each reader whose ring
//! wrapped, at its newest usable root part; the replay from them, the checkpoint
//! check and the start-at-each-checkpoint check run over the dump, the last
//! shown failing with the one rule broken on purpose: a request Core took before
//! its start point delivered again.

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::time::{Duration, Instant};

use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_recording::ids::{Dir, LogId, PipePlace};
use verbatim_recording::line::{Kind, Sent, Take};
use verbatim_recording::load::start_points;
use verbatim_scenario_replay::checks::{Base, Side, breaks};
use verbatim_scenario_replay::whole::{Checks, check_dump};
use verbatim_scenario_replay::{Options, dump as replay_dump, replay_with};

use super::dumps::{Loaded, RING, ask, dump, load, mixed, spoil, until_whole};
use super::removed::each_form_is_missed;
use super::{Guardian, Names, bound, connected, subscribe};

/// How many times Core is asked whether it is idle before the first dump,
/// which wraps its ring.
const ASKS: usize = 150;

/// How many times Core is asked again between two dumps: a third of its
/// window's worth, at about 3,600 bytes each.
const MORE: usize = 25;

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
    on_own_desktop!();
    let mut names = Names::new("checkpoints");
    names.ring = RING;
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = connected(&names.control);
    // Root parts fall due half a window apart and are written at a later
    // quiet turn, so how many a window holds depends on where the dump
    // falls.
    let loaded = until_whole(&mut client, (ASKS, MORE), lacks);
    guardian.end(&names);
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
    let from_base = Base::of(&part, base).expect("the dump replays from the oldest root part");
    assert_eq!(from_base.replayed().judge.misses, Vec::<String>::new());
    let restored = from_base
        .restored_at_quiet_turns()
        .expect("the checkpoint check");
    eprintln!("the checkpoint check restored {restored:?}");
    assert!(restored.core > 0, "the checkpoint check restored Core");
    let points = from_base
        .replay_from_each_checkpoint()
        .expect("the start-at-each-checkpoint check");
    eprintln!("replayed from root parts {points:?} after {base:?}");
    assert!(!points.core.is_empty(), "a root part after the oldest");
    let breaks = breaks(&part, base, Side::Core);
    let seen = from_base.broken(&breaks).expect("each broken rule is seen");
    assert!(!seen.is_empty(), "the rule was broken nowhere");
    eprintln!("the broken rule: {seen:?}");
}

/// What Verbatim says of its menu as it opens, by the tests' rules alone
/// (`rules/`): one gives the menu's window the class that the others name, one
/// gives the focus to the menu's first item, and one names that item.
const SAID_BY_RULES: &str = "an item named by a rule";

/// The rules a checkpoint holds judge what comes after it: Core, replayed from a
/// root part written before Verbatim's menu was opened, says of the menu what a rule
/// of each kind has it say.
#[test]
fn the_rules_a_checkpoint_holds_judge_what_comes_after_it() {
    on_own_desktop!();
    let mut names = Names::new("restored-rules");
    names.ring = RING;
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    guardian.gui_up(1);
    let mut client = connected(&names.control);
    ask(&mut client, ASKS, Instant::now() + bound());
    let said = subscribe(&names, |line| line.contains(SAID_BY_RULES));
    client
        .send(Request::OpenMenu)
        .expect("the menu is asked for");
    said.recv_timeout(bound())
        .expect("what the rules make said");
    let loaded = load(&dump(&mut client));
    guardian.end(&names);
    let start = oldest(&loaded);
    assert!(start.is_some(), "a root part of Core's to start at");
    let from_start = Base::of(&loaded.part, start).expect("the dump replays");
    let replayed = from_start.replayed();
    assert_eq!(replayed.judge.misses, Vec::<String>::new());
    assert_eq!(replayed.judge.departures, Vec::<String>::new());
    let spoken = format!("{:?}", replayed.spoken);
    assert!(spoken.contains(SAID_BY_RULES), "{spoken}");
}

/// How long Core is left silent, on its own clock, before it is dumped:
/// somewhat longer than the 3 seconds after which it pings a silent reader.
const SILENCE: Duration = Duration::from_millis(3_300);

/// The number of a harness's key that is never sent.
const NEVER: u64 = 1;

/// How many steps of Core's own timer the dump must hold: one for each of
/// two readers it pings, silent since they started, and the one that ends
/// the wait for the key that never comes.
const DUES: usize = 3;

/// Core, asked to answer once a key never sent was handled, and so left
/// silent until that wait times out, replays with no miss and no departure
/// over its own timer's steps: the replay makes each clock read of Core's
/// thread once, in order.
#[test]
fn the_steps_of_cores_timer_replay() {
    on_own_desktop!();
    let names = Names::new("silences");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = connected(&names.control);
    let answer = client.request(Request::AwaitIdle {
        after_input: Some(NEVER),
        timeout_us: u64::try_from(SILENCE.as_micros()).expect("the silence"),
    });
    assert!(
        matches!(
            answer,
            Ok(Frame::Reply {
                payload: ReplyPayload::NotIdle(_),
                ..
            })
        ),
        "{answer:?}"
    );
    let loaded = load(&dump(&mut client));
    guardian.end(&names);
    let lines = &loaded.core().lines;
    let dues = lines
        .iter()
        .filter(|line| matches!(line.line.kind, Kind::Take(Take::Timer { .. })))
        .count();
    eprintln!("{dues} steps of Core's timer");
    assert!(dues >= DUES, "{dues} steps of Core's timer");
    assert_eq!(loaded.core_from, None, "the ring holds Core's start");
    each_form_is_missed(&loaded.part, None);
    let replayed = replay_with(loaded.part, Options::default()).expect("the dump replays");
    assert_eq!(replayed.judge.misses, Vec::<String>::new());
    assert_eq!(replayed.judge.departures, Vec::<String>::new());
}

/// The messages `loaded`'s logs hold sent and those they hold read, in a dump
/// of rings that never wrapped.
fn messages(loaded: &Loaded) -> (BTreeSet<PipePlace>, BTreeSet<PipePlace>) {
    let (mut sent, mut read) = (BTreeSet::new(), BTreeSet::new());
    for line in loaded.part.logs().flat_map(|log| &log.lines) {
        if let Kind::Send(Sent::Pipe(at)) = &line.line.kind {
            sent.insert(*at);
        } else if let Kind::Receive(receive) = &line.line.kind {
            read.insert(receive.at);
        }
    }
    (sent, read)
}

/// A dump whose thread was slow between its copies, so that messages crossed
/// between them, replays with no miss and no departure, whichever side was
/// copied first: each log ends at its own copy's end, and a message read whose
/// sender's log ends before it was sent is taken from its reader's. Between
/// the two dumps it is made of, Core asks every reader once and takes their
/// answers, so the later rings hold messages of both ways that the earlier
/// lack.
#[test]
fn a_dump_with_messages_across_its_copies_replays() {
    on_own_desktop!();
    let names = Names::new("crossed-dumps");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = connected(&names.control);
    let until = Instant::now() + bound();
    ask(&mut client, 1, until);
    let first = dump(&mut client);
    ask(&mut client, 1, until);
    let second = dump(&mut client);
    guardian.end(&names);
    let of_core = |id| matches!(id, LogId::Core { .. });
    let (_, read_first) = messages(&load(&first));
    let (_, read_second) = messages(&load(&second));
    for (name, dir, core_first) in [
        ("core-copied-first", Dir::ToChild, true),
        ("core-copied-last", Dir::ToCore, false),
    ] {
        let crossed = read_second.difference(&read_first);
        let crossed = crossed.filter(|at| at.pipe.dir == dir).count();
        assert!(crossed > 0, "no message crossed {dir:?}");
        let folder = mixed(&first, &second, name, |id| of_core(id) == core_first);
        let loaded = load(&folder);
        let (sent, read) = messages(&loaded);
        let unsent = read.difference(&sent);
        let unsent = unsent.filter(|at| at.pipe.dir == dir).count();
        // Not as many as crossed: the processes run on between one dump's own
        // copies too, so a message can cross those.
        assert!(unsent > 0, "{name}: none read and not sent, of {crossed}");
        assert_eq!(loaded.core_from, None, "the ring holds Core's start");
        let judge = replay_with(loaded.part, Options::default())
            .expect("the dump replays")
            .judge;
        assert_eq!(judge.misses, Vec::<String>::new(), "{name}");
        assert_eq!(judge.departures, Vec::<String>::new(), "{name}");
        eprintln!(
            "{name}: {crossed} messages across the copies, noted {:#?}",
            judge
                .notes
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        );
    }
}

/// A dump in which one reader's ring is damaged and another's was not copied
/// replays with both named as not run: Core takes their messages from its
/// own log, so it does and answers what it did with every reader run, with
/// no miss and no departure.
#[test]
fn a_dump_with_two_readers_sections_unusable_replays_the_rest() {
    on_own_desktop!();
    let names = Names::new("unusable-readers");
    let mut guardian = Guardian::start(&names, &[], None);
    guardian.core_started();
    guardian.expect_once("Core is ready");
    let mut client = connected(&names.control);
    // Until Core has taken a message of two readers; the next dump's ring,
    // which has not wrapped, holds all that one's did.
    let found = until_whole(&mut client, (1, 1), |loaded| {
        let took = loaded.taken_from().len();
        (took < 2).then(|| format!("messages Core took of two readers, holding {took}'s"))
    });
    let folder = found.map(|_| dump(&mut client));
    guardian.end(&names);
    let folder = folder.expect("a dump that holds what the test needs");
    let whole = load(&folder);
    assert_eq!(whole.core_from, None, "the ring holds Core's start");
    let mut readers = whole.taken_from().into_iter();
    let spoiled = [readers.next(), readers.next()].map(|reader| reader.expect("a reader"));
    let whole = replay_with(whole.part, Options::default()).expect("the dump replays");
    assert_eq!(whole.judge.misses, Vec::<String>::new());
    assert!(!whole.answered.is_empty(), "Core answered the client");

    let [damaged, uncopied] = spoiled;
    spoil(&folder, damaged, true);
    spoil(&folder, uncopied, false);
    let checked =
        check_dump(&folder, Checks::Restores).expect("Core's section alone refuses a dump");
    let not_run: BTreeSet<LogId> = checked
        .checked
        .not_run
        .iter()
        .map(|each| each.reader)
        .collect();
    assert_eq!(not_run, BTreeSet::from(spoiled));
    let listed = checked.checked.outcome.expect("the rest replays");
    assert_eq!(listed.departures, Vec::<String>::new());
    let rest = replay_dump::load(&folder).expect("the rest loads");
    let rest = replay_with(rest.part, Options::default()).expect("the rest replays");
    // Without the uncopied section's bound, the cut may come later.
    assert!(
        rest.answered.starts_with(&whole.answered),
        "with every reader: {:?}\nwithout two: {:?}",
        whole.answered,
        rest.answered
    );
    assert!(rest.spoken.starts_with(&whole.spoken), "{:?}", rest.spoken);
}
