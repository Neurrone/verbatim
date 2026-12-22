//! A whole recording's checks, each run on each of its Cores' parts
//! ([`split`]): the speech and the misses ([`verdict`]), the run-twice
//! check, the checkpoint check and the start-at-each-checkpoint check
//! ([`crate::checks`]). A dump's are the same, run on its one part from
//! Core's oldest root part a replay may start at where its ring wrapped
//! ([`check_dump`]).

use std::num::{NonZeroU32, NonZeroU64};
use std::path::Path;

use verbatim_recording::load::Folder;

use crate::checks::{Base, Restores, from};
use crate::core::Spoken;
use crate::dump::NotRun;
use crate::judge::{Excuse, Judge};
use crate::parts::{Part, Unsplit, split};
use crate::report::{Verdict, verdict};
use crate::{Replayed, replay_with};

/// One generation of a recording, checked.
#[derive(Debug, PartialEq)]
pub struct Checked {
    /// The generation of its Core.
    pub generation: NonZeroU32,
    /// How many readers of its the recording holds.
    pub readers: usize,
    /// What it listed, which fails nothing.
    ///
    /// # Errors
    ///
    /// What failed, to print.
    pub outcome: Result<Listed, String>,
}

/// What the replay of a generation that passed listed.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    /// Its departures.
    pub departures: Vec<String>,
    /// What it did past the last line of a turn that may have stopped there.
    pub excused: Vec<Excuse>,
    /// How many utterances its speech, held against the recording's, holds.
    pub utterances: usize,
    /// How many times the checkpoint check restored Core and the readers.
    pub restores: Restores,
}

/// A dump, checked.
#[derive(Debug, PartialEq)]
pub struct DumpChecked {
    /// Its one generation, checked over the readers the replay runs.
    pub checked: Checked,
    /// Each reader the replay does not run: a miss each, which whoever
    /// reads this must fail on beside `checked`'s outcome.
    pub not_run: Vec<NotRun>,
    /// The root part of Core's the checks started at, where its ring
    /// wrapped; none for Core's start.
    pub base: Option<NonZeroU64>,
}

/// Checks each generation the recording `folder` holds, in order; one whose
/// readers have no Core's log fails with the miss that names it.
///
/// # Errors
///
/// When the recording holds no Core, or two of one generation.
pub fn check(folder: Folder) -> Result<Vec<Checked>, Unsplit> {
    let split = split(folder)?;
    let parts = split.parts.iter().map(|part| Checked {
        generation: part.generation(),
        readers: part.logs().filter(|log| crate::is_reader(log.id)).count(),
        outcome: check_part(part, None),
    });
    let coreless = split.coreless.iter().map(|coreless| Checked {
        generation: coreless.generation,
        readers: coreless.readers.len(),
        outcome: Err(coreless.to_string()),
    });
    let mut checked: Vec<Checked> = parts.chain(coreless).collect();
    checked.sort_by_key(|each| each.generation);
    Ok(checked)
}

/// Checks the dump in `folder` ([`crate::dump::load`]) as [`check`] checks
/// a recording's part, from Core's oldest root part a replay may start at
/// where its ring wrapped ([`crate::dump::Dump::base`]), each wrapped reader
/// from its oldest too. A reader the replay does not run leaves the rest
/// checked, and is listed.
///
/// # Errors
///
/// The dump does not load.
pub fn check_dump(folder: &Path) -> Result<DumpChecked, String> {
    let dump = crate::dump::load(folder)?;
    let base = dump.base();
    let part = &dump.part;
    Ok(DumpChecked {
        checked: Checked {
            generation: part.generation(),
            readers: part.logs().filter(|log| crate::is_reader(log.id)).count(),
            outcome: check_part(part, base),
        },
        not_run: dump.not_run,
        base,
    })
}

/// Replays `part` twice from Core's root part `base`, or its start: each
/// must say what the recording said with no miss, and the two must do the
/// same; then the two checks over its checkpoints, against the second,
/// their base. Gives what it listed.
fn check_part(part: &Part, base: Option<NonZeroU64>) -> Result<Listed, String> {
    let first = replay_with(part.clone(), from(base)).map_err(|error| error.to_string())?;
    if let Verdict::Differs(text) = verdict(&first) {
        return Err(text);
    }
    let second = Base::of(part, base)?;
    twice(&first, second.replayed())?;
    let restores = second.restored_at_quiet_turns()?;
    second.replay_from_each_checkpoint()?;
    let utterances = first
        .recorded
        .iter()
        .filter(|spoken| matches!(spoken, Spoken::Say(..)))
        .count();
    let Judge {
        departures,
        excused,
        ..
    } = first.judge;
    Ok(Listed {
        departures,
        excused,
        utterances,
        restores,
    })
}

/// The run-twice check: two replays of one recording said the same and were
/// judged alike.
fn twice(first: &Replayed, second: &Replayed) -> Result<(), String> {
    if first.spoken != second.spoken || first.judge != second.judge {
        return Err(format!(
            "two replays differ:\n  first {:?}\n  second {:?}",
            first.judge, second.judge
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::Replayed;
    use crate::core::Spoken;
    use crate::judge::Judge;

    fn replayed(spoken: Vec<Spoken>, departures: Vec<String>) -> Replayed {
        Replayed {
            spoken_at: vec![0; spoken.len()],
            spoken,
            recorded: Vec::new(),
            words: BTreeMap::new(),
            judge: Judge {
                misses: Vec::new(),
                departures,
                excused: Vec::new(),
            },
            answered: Vec::new(),
            restored: 0,
            readers_restored: 0,
            readers_from_recorded: 0,
        }
    }

    /// Two replays that said or departed otherwise fail the run-twice
    /// check; two alike pass it.
    #[test]
    fn two_replays_that_differ_fail_the_run_twice_check() {
        let said = || vec![Spoken::StopAll];
        assert!(super::twice(&replayed(said(), Vec::new()), &replayed(said(), Vec::new())).is_ok());
        assert!(
            super::twice(
                &replayed(said(), Vec::new()),
                &replayed(Vec::new(), Vec::new())
            )
            .is_err()
        );
        let departed = vec!["departure".to_owned()];
        assert!(super::twice(&replayed(said(), Vec::new()), &replayed(said(), departed)).is_err());
    }
}
