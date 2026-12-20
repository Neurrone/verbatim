//! The checks of Core's checkpoints over a real run
//! (`docs/design/trace.md`, "5. Load and replay"), each a test's:
//!
//! - The checkpoint check: replayed with Core restored from its own saved
//!   form at each quiet turn, the recording must say, answer and be judged
//!   as it is replayed plainly.
//! - The start-at-each-checkpoint check: replayed from each of Core's root
//!   parts a replay may start at ([`start_points`]) after a base (Core's
//!   start, or an earlier root part), Core must say and answer what the
//!   replay from the base says and answers after that part, and miss and
//!   depart nowhere it does not.
//!
//! A replay from a root part keeps every line of the log, for the content
//! of the hand-offs taken after it ("Content before a start point"); only
//! Core's turns before it are not run. Both run over each sealed
//! recording the replay runs (`main.rs`, `tests/broken.rs`), and over a
//! real dump in `verbatim-guardian`'s checkpoint test.

use std::num::NonZeroU64;

use verbatim_recording::ids::LogId;
use verbatim_recording::load::{Folder, start_points};

use crate::core::Spoken;
use crate::recording::Unloaded;
use crate::{Options, Replayed, replay_with};

/// The checkpoint check over `folder`, Core replayed from its root part
/// numbered `base`, or from its start. Gives how many times it restored
/// Core.
///
/// # Errors
///
/// What differs, or why it did not replay.
pub fn restored_at_quiet_turns(folder: &Folder, base: Option<NonZeroU64>) -> Result<usize, String> {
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
    Ok(restored.restored)
}

/// The start-at-each-checkpoint check over `folder`, against Core
/// replayed from its root part numbered `base`, or from its start, the
/// one rule broken on purpose when `broken`
/// ([`Options::deliver_before_start`]). Gives the root parts after `base`
/// it started at.
///
/// # Errors
///
/// What differs from the first root part it differs at, or why it did not
/// replay.
pub fn from_each_checkpoint(
    folder: &Folder,
    base: Option<NonZeroU64>,
    broken: bool,
) -> Result<Vec<NonZeroU64>, String> {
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
                deliver_before_start: broken,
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
        if said != after {
            return Err(format!(
                "from Core's root part at line {point}, Core said {said:?}; from its start, after it, {after:?}"
            ));
        }
        let answered: Vec<&(u64, String)> = from.answered.iter().collect();
        let answered_after: Vec<&(u64, String)> = whole
            .answered
            .iter()
            .filter(|(at, _)| *at > point.get())
            .collect();
        if answered != answered_after {
            return Err(format!(
                "from Core's root part at line {point}, Core answered {answered:?}; from its start, after it, {answered_after:?}"
            ));
        }
        let departed = from
            .judge
            .departures
            .iter()
            .find(|departure| !whole.judge.departures.contains(departure));
        if let Some(departure) = departed {
            return Err(format!(
                "from Core's root part at line {point}, a departure its start has not: {departure}"
            ));
        }
        let unmissed = from
            .judge
            .misses
            .iter()
            .find(|miss| !whole.judge.misses.contains(miss));
        if let Some(miss) = unmissed {
            return Err(format!(
                "from Core's root part at line {point}, a miss its start has not: {miss}"
            ));
        }
    }
    Ok(points)
}

/// Options starting Core at its root part numbered `base`, or at its
/// start.
fn from(base: Option<NonZeroU64>) -> Options {
    Options {
        core_from: base,
        ..Options::default()
    }
}

/// The replay of `folder` as `options` say.
fn run(folder: &Folder, options: Options) -> Result<Replayed, String> {
    replay_with(folder.clone(), options).map_err(|unloaded: Unloaded| unloaded.to_string())
}
