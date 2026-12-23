//! A whole recording's checks, each run on each of its Cores' parts
//! ([`split`]): the speech and the misses ([`verdict`]), and, where they are
//! asked for ([`Checks::Restores`]), the run-twice check, the checkpoint check
//! and the start-at-each-checkpoint check ([`crate::checks`]). A dump's are the
//! same, run on its one part from
//! Core's oldest root part a replay may start at where its ring wrapped
//! ([`check_dump`]).

use std::num::{NonZeroU32, NonZeroU64};
use std::path::Path;

use verbatim_recording::line::Header;
use verbatim_recording::load::{Folder, Log, start_points, startless};

use crate::checks::{Base, Restores, from};
use crate::core::Spoken;
use crate::dump::{NotRun, PassedOver, WhyNotRun};
use crate::judge::{Judge, Note};
use crate::keep::Build;
use crate::parts::{Part, Unsplit, split};
use crate::report::{Verdict, verdict};
use crate::{Replayed, replay_with};

/// One generation of a recording, checked.
#[derive(Debug, PartialEq)]
pub struct Checked {
    /// The generation of its Core.
    pub generation: NonZeroU32,
    /// How many readers of its the recording holds, those not run among them.
    pub readers: usize,
    /// The root part of Core's the checks started at, where its log lacks its
    /// start; none for Core's start.
    pub base: Option<NonZeroU64>,
    /// Each reader the replay does not run: a miss each, which whoever
    /// reads this must fail on beside the outcome.
    pub not_run: Vec<NotRun>,
    /// What it listed, which fails nothing.
    ///
    /// # Errors
    ///
    /// What failed, to print.
    pub outcome: Result<Listed, String>,
}

/// Whose recording is replayed, which says what its departures do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    /// A scenario's, or a run that is to be kept as one's.
    Scenario,
    /// One opened by its path, or a dump.
    Opened,
}

impl Of {
    /// Whether a departure fails the replay of a log with this header: in a
    /// scenario's recording, and wherever this build made the log, whose code
    /// then does otherwise than it did. In what another build made it is
    /// listed: the code may have been changed on purpose.
    fn fails_departures(self, header: &Header) -> bool {
        self == Self::Scenario || Build::of(header) == Build::this()
    }
}

/// What is asked of a recording beyond one replay that is judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checks {
    /// Nothing.
    Plain,
    /// That Core and the readers go on alike when restored from their own saved
    /// states ([`crate::checks`]).
    Restores,
}

/// What the replay of a generation that passed listed.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    /// Its departures, in what another build made ([`Of`]).
    pub departures: Vec<String>,
    /// Where a thread's replay stopped at its last recorded line.
    pub notes: Vec<Note>,
    /// How many utterances its speech, held against the recording's, holds.
    pub utterances: usize,
    /// How many times the checkpoint check restored Core and the readers; none
    /// where it was not asked for.
    pub restores: Option<Restores>,
}

/// A dump, checked.
#[derive(Debug, PartialEq)]
pub struct DumpChecked {
    /// Its one generation, checked over the readers the replay runs.
    pub checked: Checked,
    /// Each reader it lacks that is no miss, to name.
    pub passed_over: Vec<PassedOver>,
}

impl DumpChecked {
    /// What a dump whose checks passed does not show, a line each, of what
    /// an end-to-end scenario's `check dump` asks a run to show: a replay
    /// from a checkpoint of Core's, Core restored from its own saved form,
    /// and speech held to the run's.
    #[must_use]
    pub fn unshown(&self) -> Vec<&'static str> {
        let Ok(listed) = &self.checked.outcome else {
            return Vec::new();
        };
        [
            (
                self.checked.base.is_none(),
                "Core's ring did not wrap, so the replay started at Core's start, at none of its checkpoints",
            ),
            (
                listed.restores.is_none_or(|restores| restores.core == 0),
                "the checkpoint check restored Core nowhere",
            ),
            (
                listed.utterances == 0,
                "the replay held no speech to the run's",
            ),
        ]
        .into_iter()
        .filter_map(|(lacks, what)| lacks.then_some(what))
        .collect()
    }
}

/// Checks each generation the recording `folder` holds, `of` what it is, in order, by
/// `checks`, a Core and each reader whose log begins in mid-run from its oldest root part a replay
/// may start at. One whose readers have no Core's log fails with the miss that
/// names it, and so does one whose Core has no such part; a reader with none is
/// left out and listed.
///
/// # Errors
///
/// When the recording holds no Core, or two of one generation.
pub fn check(folder: Folder, of: Of, checks: Checks) -> Result<Vec<Checked>, Unsplit> {
    let of_reader = |log: &Log| crate::is_reader(log.id);
    let (unrun, logs) =
        (folder.logs.into_iter()).partition::<Vec<Log>, _>(|log| of_reader(log) && startless(log));
    let split = split(Folder { logs })?;
    let parts = split.parts.into_iter().map(|part| {
        let generation = part.generation();
        let of_this = |log: &&Log| log.id.generation() == Some(generation);
        let not_run = unrun.iter().filter(of_this).map(|log| NotRun {
            reader: log.id,
            why: WhyNotRun::NoWholeCheckpoint,
        });
        let not_run: Vec<NotRun> = not_run.collect();
        let core = part.core();
        let base = core.lacks.and_then(|_| start_points(core).first().copied());
        Checked {
            generation,
            readers: (part.logs().filter(|log| of_reader(log)).count())
                .saturating_add(not_run.len()),
            base,
            not_run,
            outcome: if startless(core) {
                Err(format!(
                    "{} lacks its start and holds no whole checkpoint a replay may start at",
                    core.id
                ))
            } else {
                check_part(part, base, (of, checks))
            },
        }
    });
    let coreless = split.coreless.iter().map(|coreless| Checked {
        generation: coreless.generation,
        readers: coreless.readers.len(),
        base: None,
        not_run: Vec::new(),
        outcome: Err(coreless.to_string()),
    });
    let mut checked: Vec<Checked> = parts.chain(coreless).collect();
    checked.sort_by_key(|each| each.generation);
    Ok(checked)
}

/// Checks the dump in `folder` ([`crate::dump::load`]) as [`check`] checks
/// a recording's part, from Core's oldest root part a replay may start at
/// where its ring wrapped ([`crate::dump::Dump::base`]), each wrapped reader
/// from its oldest too, by `checks`. A reader the replay does not run leaves the rest
/// checked, and is listed.
///
/// # Errors
///
/// The dump does not load.
pub fn check_dump(folder: &Path, checks: Checks) -> Result<DumpChecked, String> {
    let dump = crate::dump::load(folder)?;
    let base = dump.base();
    let part = dump.part;
    Ok(DumpChecked {
        checked: Checked {
            generation: part.generation(),
            readers: part.logs().filter(|log| crate::is_reader(log.id)).count(),
            base,
            outcome: check_part(part, base, (Of::Opened, checks)),
            not_run: dump.not_run,
        },
        passed_over: dump.passed_over,
    })
}

/// Replays `part` from Core's root part `base`, or its start: it must say what
/// the recording said with no miss, and depart nowhere where `of` says that a
/// departure fails it. By [`Checks::Restores`] it is replayed again, which must
/// do the same, and held to the two checks over its checkpoints, against the
/// second, their base. Gives what it listed.
fn check_part(
    part: Part,
    base: Option<NonZeroU64>,
    (of, checks): (Of, Checks),
) -> Result<Listed, String> {
    let fails_departures = of.fails_departures(&part.core().header);
    let again = (checks == Checks::Restores).then(|| part.clone());
    let first = replay_with(part, from(base)).map_err(|error| error.to_string())?;
    if let Verdict::Differs(text) = verdict(&first) {
        return Err(text);
    }
    let departures = &first.judge.departures;
    if !departures.is_empty() && fails_departures {
        return Err(departures.join("\n"));
    }
    let restores = match &again {
        None => None,
        Some(part) => {
            let second = Base::of(part, base)?;
            twice(&first, second.replayed())?;
            let restores = second.restored_at_quiet_turns()?;
            second.replay_from_each_checkpoint()?;
            Some(restores)
        }
    };
    let utterances = first
        .recorded
        .iter()
        .filter(|spoken| matches!(spoken, Spoken::Say(..)))
        .count();
    let Judge {
        departures, notes, ..
    } = first.judge;
    Ok(Listed {
        departures,
        notes,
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
    use std::num::{NonZeroU32, NonZeroU64};

    use super::{Checked, DumpChecked, Listed};
    use crate::Replayed;
    use crate::checks::Restores;
    use crate::core::Spoken;
    use crate::judge::Judge;

    fn replayed(spoken: Vec<Spoken>, departures: Vec<String>) -> Replayed {
        Replayed {
            spoken_at: vec![0; spoken.len()],
            spoken,
            recorded: Vec::new(),
            judge: Judge {
                misses: Vec::new(),
                departures,
                notes: Vec::new(),
            },
            answered: Vec::new(),
            restored: 0,
            readers_restored: 0,
            readers_from_recorded: 0,
        }
    }

    /// A dump that passed its checks from a root part of Core's `base`, or
    /// its start.
    fn passed(base: Option<u64>, core: usize, utterances: usize) -> DumpChecked {
        DumpChecked {
            checked: Checked {
                generation: NonZeroU32::MIN,
                readers: 2,
                base: base.and_then(NonZeroU64::new),
                not_run: Vec::new(),
                outcome: Ok(Listed {
                    departures: Vec::new(),
                    notes: Vec::new(),
                    utterances,
                    restores: Some(Restores { core, readers: 1 }),
                }),
            },
            passed_over: Vec::new(),
        }
    }

    /// A dump replayed from a root part of Core's, restoring Core and saying
    /// something, shows all a scenario asks; one from Core's start, one
    /// restoring Core nowhere and one saying nothing each lack that; and one
    /// that failed its checks is not said to lack more.
    #[test]
    fn a_dump_shows_a_checkpoint_cores_restore_and_speech() {
        assert_eq!(passed(Some(90), 3, 4).unshown(), Vec::<&str>::new());
        for (dump, lacks) in [
            (passed(None, 3, 4), "did not wrap"),
            (passed(Some(90), 0, 4), "restored Core nowhere"),
            (passed(Some(90), 3, 0), "held no speech"),
        ] {
            let unshown = dump.unshown();
            assert!(
                matches!(unshown.as_slice(), [only] if only.contains(lacks)),
                "{lacks}: {unshown:?}"
            );
        }
        let mut plain = passed(Some(90), 3, 4);
        if let Ok(listed) = &mut plain.checked.outcome {
            listed.restores = None;
        }
        assert!(plain.unshown()[0].contains("restored Core nowhere"));
        let mut differs = passed(None, 0, 0);
        differs.checked.outcome = Err("utterance 1".to_owned());
        assert_eq!(differs.unshown(), Vec::<&str>::new());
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
