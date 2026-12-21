//! The checks of Core's and the readers' checkpoints over a real run
//! (`docs/design/trace.md`, "5. Load and replay"), each a test's:
//!
//! - The checkpoint check: replayed with Core and each reader's root
//!   restored from their own saved forms at each quiet turn, the recording
//!   must say, answer and be judged as it is replayed plainly. A worker and
//!   the registrations are restored only at a reader's start point: the
//!   design restores the parts of a whole checkpoint, and asks no restore
//!   of a worker at its own quiet points.
//! - The start-at-each-checkpoint check: replayed from each of Core's root
//!   parts a replay may start at ([`start_points`]) after a base (Core's
//!   start, or an earlier root part), Core must say and answer what the
//!   replay from the base says and answers after that part, and miss and
//!   depart nowhere it does not. Replayed with one reader started at each
//!   of its root parts a replay may start at after its base (its start, or
//!   for a wrapped log its oldest such part), Core must say and answer all
//!   it does from the base, and the replay miss and depart nowhere it does
//!   not.
//!
//! A replay from a root part keeps every line of the log, for the content
//! of the hand-offs taken after it ("Content before a start point"); only
//! the turns before each thread's start point are not run. Both run over
//! each sealed recording the replay runs (`main.rs`, `tests/broken.rs`),
//! and over real dumps in `verbatim-guardian`'s checkpoint tests.

use std::num::NonZeroU64;

use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::load::{Folder, start_points};

use crate::core::Spoken;
use crate::reader::reads_back;
use crate::recording::{Process, Unloaded, hand_of, reader_role};
use crate::{Options, ReadersFrom, Replayed, replay_with};

/// How many times the checkpoint check restored Core and the readers'
/// roots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Restores {
    /// Core's.
    pub core: usize,
    /// The readers' roots'.
    pub readers: usize,
}

/// The checkpoint check over `folder`, Core replayed from its root part
/// numbered `base`, or from its start, each wrapped reader from its oldest
/// root part a replay may start at. Gives how many times it restored Core
/// and the readers' roots.
///
/// # Errors
///
/// What differs, or why it did not replay.
pub fn restored_at_quiet_turns(
    folder: &Folder,
    base: Option<NonZeroU64>,
) -> Result<Restores, String> {
    let plain = run(folder, from(base))?;
    let restored = run(
        folder,
        Options {
            restore_at_quiet: true,
            ..from(base)
        },
    )?;
    if plain.spoken != restored.spoken {
        return Err(format!(
            "restored at each quiet turn, Core said {:?}; replayed plainly, {:?}",
            restored.spoken, plain.spoken
        ));
    }
    if plain.answered != restored.answered {
        return Err(format!(
            "restored at each quiet turn, Core answered {:?}; replayed plainly, {:?}",
            restored.answered, plain.answered
        ));
    }
    if plain.judge.misses != restored.judge.misses
        || plain.judge.departures != restored.judge.departures
    {
        return Err(format!(
            "restored at each quiet turn, the replay found {:?}; replayed plainly, {:?}",
            restored.judge, plain.judge
        ));
    }
    Ok(Restores {
        core: restored.restored,
        readers: restored.readers_restored,
    })
}

/// Which side of the one rule the start-at-each-checkpoint check breaks
/// on purpose ([`Options::deliver_before_start`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Broken {
    /// Neither.
    No,
    /// Core's: replayed from each of its root parts.
    Core,
    /// That of the readers of this role, each replayed from each of its
    /// root parts; Core and the other readers as they should be.
    Readers(ReaderRole),
}

/// The root parts the start-at-each-checkpoint check started at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Started {
    /// Core's.
    pub core: Vec<NonZeroU64>,
    /// The readers', each with its log.
    pub readers: Vec<(LogId, NonZeroU64)>,
}

/// The start-at-each-checkpoint check over `folder`, against Core
/// replayed from its root part numbered `base`, or from its start, and each
/// wrapped reader from its oldest root part a replay may start at; the one
/// rule broken on purpose as `broken` says. Gives the root parts after the
/// bases it started at.
///
/// # Errors
///
/// What differs from the first root part it differs at, or why it did not
/// replay.
pub fn from_each_checkpoint(
    folder: &Folder,
    base: Option<NonZeroU64>,
    broken: Broken,
) -> Result<Started, String> {
    let core = folder
        .logs
        .iter()
        .find(|log| matches!(log.id, LogId::Core { .. }))
        .ok_or("the recording holds no Core")?;
    let mut points = start_points(core);
    points.retain(|point| base.is_none_or(|base| *point > base));
    let whole = run(folder, from(base))?;
    for point in &points {
        let from = run(
            folder,
            Options {
                core_from: Some(*point),
                readers_from: ReadersFrom::Oldest,
                deliver_before_start: broken == Broken::Core,
                ..Options::default()
            },
        )?;
        let after: Vec<&Spoken> = whole
            .spoken_at
            .iter()
            .zip(&whole.spoken)
            .filter(|(at, _)| **at > point.get())
            .map(|(_, spoken)| spoken)
            .collect();
        let said: Vec<&Spoken> = from.spoken.iter().collect();
        let answered: Vec<&(u64, String)> = from.answered.iter().collect();
        let answered_after: Vec<&(u64, String)> = whole
            .answered
            .iter()
            .filter(|(at, _)| *at > point.get())
            .collect();
        let what = format!("Core's root part at line {point}");
        alike(&what, (&said, &after), (&answered, &answered_after))?;
        unlike_nowhere(&what, &from, &whole)?;
    }
    let readers = reader_points(folder);
    for (log, point) in &readers {
        let from = run(
            folder,
            Options {
                readers_from: ReadersFrom::At(*log, *point),
                deliver_before_start: reader_role(*log).map(Broken::Readers) == Some(broken),
                ..from(base)
            },
        )?;
        let what = format!("{log}'s root part at line {point}");
        let said: Vec<&Spoken> = from.spoken.iter().collect();
        let whole_said: Vec<&Spoken> = whole.spoken.iter().collect();
        let answered: Vec<&(u64, String)> = from.answered.iter().collect();
        let whole_answered: Vec<&(u64, String)> = whole.answered.iter().collect();
        alike(&what, (&said, &whole_said), (&answered, &whole_answered))?;
        unlike_nowhere(&what, &from, &whole)?;
    }
    Ok(Started {
        core: points,
        readers,
    })
}

/// Each reader's root parts a replay may start at after its base: its
/// start, or for a wrapped log its oldest such part.
#[must_use]
pub fn reader_points(folder: &Folder) -> Vec<(LogId, NonZeroU64)> {
    let mut points = Vec::new();
    for log in &folder.logs {
        if !matches!(log.id, LogId::Reader { .. }) {
            continue;
        }
        let mut each = start_points(log);
        let wrapped = Process::of(log.clone()).window_start().is_some();
        if wrapped && !each.is_empty() {
            each.remove(0);
        }
        points.extend(each.into_iter().map(|point| (log.id, point)));
    }
    points
}

/// Reads back every item a thread of a reader in `folder` handed its root,
/// as the replay does to deliver one from its recorded content: each must
/// write as its line holds it. Gives how many it read.
///
/// # Errors
///
/// The first line that does not.
pub fn items_read_back(folder: &Folder) -> Result<usize, String> {
    let mut read: usize = 0;
    for log in &folder.logs {
        if !matches!(log.id, LogId::Reader { .. }) {
            continue;
        }
        let process = Process::of(log.clone());
        let main = process.named("main");
        for (place, line) in process.lines.iter().enumerate() {
            if process.thread_of(place) == main {
                continue;
            }
            let Some(text) = hand_of(&line.kind) else {
                continue;
            };
            let content = serde_json::from_str(text).map_err(|error| error.to_string())?;
            reads_back(log.id, &content)
                .map_err(|why| format!("{}'s hand-off at place {place}: {why}", log.id))?;
            read = read.saturating_add(1);
        }
    }
    Ok(read)
}

/// Control answers, each with the number of the line its turn began at.
type Answers<'a> = &'a [&'a (u64, String)];

/// Fails where what a replay from `what` said or answered differs from
/// what the base's did.
fn alike(
    what: &str,
    (said, base_said): (&[&Spoken], &[&Spoken]),
    (answered, base_answered): (Answers<'_>, Answers<'_>),
) -> Result<(), String> {
    if said != base_said {
        return Err(format!(
            "from {what}, Core said {said:?}; from the base, {base_said:?}"
        ));
    }
    if answered != base_answered {
        return Err(format!(
            "from {what}, Core answered {answered:?}; from the base, {base_answered:?}"
        ));
    }
    Ok(())
}

/// Fails at a departure or a miss the replay from `what`, `from`, has and
/// the base's, `whole`, has not: one way only, since the base sees turns a
/// later start skips.
fn unlike_nowhere(what: &str, from: &Replayed, whole: &Replayed) -> Result<(), String> {
    let departed = from
        .judge
        .departures
        .iter()
        .find(|departure| !whole.judge.departures.contains(departure));
    if let Some(departure) = departed {
        return Err(format!(
            "from {what}, a departure the base has not: {departure}"
        ));
    }
    let unmissed = from
        .judge
        .misses
        .iter()
        .find(|miss| !whole.judge.misses.contains(miss));
    if let Some(miss) = unmissed {
        return Err(format!("from {what}, a miss the base has not: {miss}"));
    }
    Ok(())
}

/// Options starting Core at its root part numbered `base`, or at its
/// start, and each wrapped reader at its oldest root part a replay may
/// start at.
fn from(base: Option<NonZeroU64>) -> Options {
    Options {
        core_from: base,
        readers_from: ReadersFrom::Oldest,
        ..Options::default()
    }
}

/// The replay of `folder` as `options` say.
fn run(folder: &Folder, options: Options) -> Result<Replayed, String> {
    replay_with(folder.clone(), options).map_err(|unloaded: Unloaded| unloaded.to_string())
}
