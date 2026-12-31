//! The checks of Core's and the readers' checkpoints over a real run
//! (`books/dev/src/explanation/design/dumps.md`, "Replaying a dump"), each a
//! test's:
//!
//! - The checkpoint check: replayed with Core, speech's thread and each
//!   reader's root restored from their own saved forms at each quiet turn, the recording
//!   must say, answer and be judged, its notes among it, as it is replayed
//!   plainly, which also shows that a replay is repeatable. A worker and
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
//! the turns before each thread's start point are not run. Both hold their
//! replays against one replay from the base ([`Base`]), and run over
//! each recording replayed by [`Checks::Restores`], and over real dumps in
//! `verbatim-guardian`'s checkpoint tests. A run is recorded with no checkpoint
//! unless it is recorded from mid-run, so the second does nothing over a
//! scenario's recording.
//!
//! [`Checks::Restores`]: crate::whole::Checks::Restores

use std::num::NonZeroU64;

use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::load::{Log, start_points};
use verbatim_recording::threads;

use crate::core::Spoken;
use crate::judge::Judge;
use crate::parts::Part;
use crate::reader::reads_back;
use crate::recording::{Process, Unloaded, hand_of, reader_role};
use crate::{Again, Options, ReadersFrom, Replayed, replay_with};

/// How many times the checkpoint check restored Core, speech's thread and the
/// readers' roots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Restores {
    /// Core's.
    pub core: usize,
    /// Speech's thread's.
    pub speech: usize,
    /// The readers' roots'.
    pub readers: usize,
}

/// A part replayed plainly from the checks' base, once for every check of
/// it: Core from its root part numbered [`Self::start`], or from its start,
/// and each wrapped reader from its oldest root part a replay may start at.
#[derive(Debug)]
pub struct Base<'a> {
    part: &'a Part,
    start: Option<NonZeroU64>,
    whole: Replayed,
}

impl<'a> Base<'a> {
    /// Replays `part` from Core's root part numbered `start`, or from
    /// Core's own start for none.
    ///
    /// # Errors
    ///
    /// Why it did not replay.
    pub fn of(part: &'a Part, start: Option<NonZeroU64>) -> Result<Self, String> {
        let whole = run(part, from(start))?;
        Ok(Self { part, start, whole })
    }

    /// The replay from the base.
    #[must_use]
    pub const fn replayed(&self) -> &Replayed {
        &self.whole
    }

    /// The replay from the base, its checks made.
    #[must_use]
    pub fn into_replayed(self) -> Replayed {
        self.whole
    }

    /// The checkpoint check. Gives how many times it restored Core, speech and the
    /// readers' roots.
    ///
    /// # Errors
    ///
    /// What differs, or why it did not replay.
    pub fn restored_at_quiet_turns(&self) -> Result<Restores, String> {
        let restored = run(
            self.part,
            Options {
                restore_at_quiet: true,
                ..from(self.start)
            },
        )?;
        restored_alike(&self.whole, &restored)
    }

    /// The start-at-each-checkpoint check. Gives the root parts after the
    /// bases it started at.
    ///
    /// # Errors
    ///
    /// What differs from the first root part it differs at, or why it did
    /// not replay.
    pub fn replay_from_each_checkpoint(&self) -> Result<Started, String> {
        let started = Started {
            core: core_points(self.part, self.start),
            readers: reader_points(self.part),
        };
        for point in &started.core {
            self.replay_from_core_point(*point)??;
        }
        for at in &started.readers {
            self.replay_from_reader_point(*at)??;
        }
        Ok(started)
    }

    /// The start-at-each-checkpoint check at each of `breaks`, broken so:
    /// what it found at each, a message of the process that took one input
    /// twice, which its log or the reader's of it holds none of.
    ///
    /// # Errors
    ///
    /// The first break it found no such message at, or why it did not replay.
    pub fn broken(&self, breaks: &[Break]) -> Result<Vec<String>, String> {
        let mut seen = Vec::new();
        for each in breaks {
            let Break { point, again } = *each;
            let log = again.log();
            let cores = log == self.part.core().id;
            let options = if cores {
                from(Some(point))
            } else {
                Options {
                    readers_from: ReadersFrom::At(log, point),
                    ..from(self.start)
                }
            };
            let broken = run(
                self.part,
                Options {
                    deliver_again: Some(again),
                    ..options
                },
            )?;
            // One too many, or one of Core's numbered or timed otherwise.
            let more = format!("miss {log}: a message at place ");
            let Judge {
                misses, departures, ..
            } = broken.judge;
            let more = misses.into_iter().find(|miss| miss.starts_with(&more));
            let other = departures
                .into_iter()
                .find(|differs| cores && differs.contains(": Core's message at place "));
            let base = &self.whole.judge;
            let found = more.filter(|miss| !base.misses.contains(miss));
            let other = other.filter(|differs| !base.departures.contains(differs));
            seen.push(found.or(other).ok_or_else(|| {
                format!("no message showed the broken rule at line {point} of {log}")
            })?);
        }
        Ok(seen)
    }

    /// Core replayed from its root part `point`, against the base's replay.
    ///
    /// # Errors
    ///
    /// It did not replay.
    fn replay_from_core_point(&self, point: NonZeroU64) -> Result<Found, String> {
        let from = run(self.part, from(Some(point)))?;
        let after: Vec<&Spoken> = self
            .whole
            .spoken_at
            .iter()
            .zip(&self.whole.spoken)
            .filter(|(at, _)| **at > point.get())
            .map(|(_, spoken)| spoken)
            .collect();
        let said: Vec<&Spoken> = from.spoken.iter().collect();
        let answered: Vec<&(u64, String)> = from.answered.iter().collect();
        let answered_after: Vec<&(u64, String)> = self
            .whole
            .answered
            .iter()
            .filter(|(at, _)| *at > point.get())
            .collect();
        let what = format!("Core's root part at line {point}");
        Ok(alike(&what, (&said, &after), (&answered, &answered_after))
            .and_then(|()| unlike_nowhere(&what, &from, &self.whole)))
    }

    /// The reader of a log replayed from its root part, `at`, against the base's
    /// replay.
    ///
    /// # Errors
    ///
    /// It did not replay.
    fn replay_from_reader_point(&self, at: (LogId, NonZeroU64)) -> Result<Found, String> {
        let (log, point) = at;
        let from = run(
            self.part,
            Options {
                readers_from: ReadersFrom::At(log, point),
                ..from(self.start)
            },
        )?;
        let what = format!("{log}'s root part at line {point}");
        let said: Vec<&Spoken> = from.spoken.iter().collect();
        let whole_said: Vec<&Spoken> = self.whole.spoken.iter().collect();
        let answered: Vec<&(u64, String)> = from.answered.iter().collect();
        let whole_answered: Vec<&(u64, String)> = self.whole.answered.iter().collect();
        Ok(
            alike(&what, (&said, &whole_said), (&answered, &whole_answered))
                .and_then(|()| unlike_nowhere(&what, &from, &self.whole)),
        )
    }
}

/// Holds a replay whose Core and roots were restored at each quiet turn,
/// `restored`, against the plain one, `plain`. No job of Core's start waits for
/// anything, so the end of its start's turn is a quiet one: a Core that went on from
/// there and was restored nowhere was not checked, and fails.
fn restored_alike(plain: &Replayed, restored: &Replayed) -> Result<Restores, String> {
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
    if plain.judge != restored.judge {
        return Err(format!(
            "restored at each quiet turn, the replay found {:?}; replayed plainly, {:?}",
            restored.judge, plain.judge
        ));
    }
    if plain.start_ended && restored.restored == 0 {
        return Err(
            "the checkpoint check restored Core nowhere, though its start's turn ended \
             and it went on"
                .to_owned(),
        );
    }
    Ok(Restores {
        core: restored.restored,
        speech: restored.speech_restored,
        readers: restored.readers_restored,
    })
}

/// Whose rule a [`Break`] breaks: what it is restored from, delivered to it
/// again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Core's, replayed from its root parts.
    Core,
    /// That of the readers of this role, each replayed from its root parts;
    /// Core and the other readers as they should be.
    Readers(ReaderRole),
}

/// The one rule broken on purpose at a root part ([`Options::deliver_again`]).
/// [`breaks`] alone makes one, where the break shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Break {
    point: NonZeroU64,
    again: Again,
}

/// The root parts the start-at-each-checkpoint check started at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Started {
    /// Core's.
    pub core: Vec<NonZeroU64>,
    /// The readers', each with its log.
    pub readers: Vec<(LogId, NonZeroU64)>,
}

/// The one rule broken on `side` at each root part the check starts at after
/// the base, those at which the break shows: none where `part` holds none.
#[must_use]
pub fn breaks(part: &Part, base: Option<NonZeroU64>, side: Side) -> Vec<Break> {
    let core = Process::of(part.core().clone());
    match side {
        Side::Core => {
            let readers = reader_starts(part);
            core_points(part, base)
                .into_iter()
                .filter_map(|point| {
                    let again = Again::of_core(&core, core.place(point.get())?, &readers)?;
                    Some(Break { point, again })
                })
                .collect()
        }
        Side::Readers(role) => {
            let mut breaks = Vec::new();
            for log in part.logs().filter(|log| reader_role(log.id) == Some(role)) {
                let points = points_after_base(log);
                if points.is_empty() {
                    continue;
                }
                let reader = Process::of(log.clone());
                breaks.extend(points.into_iter().filter_map(|point| {
                    let again = Again::of_reader(&reader, &core, reader.place(point.get())?)?;
                    Some(Break { point, again })
                }));
            }
            breaks
        }
    }
}

/// Each reader the checks replay, with the place its replay starts at: its
/// base, as [`reader_points`] has it. A wrapped one with no base is not run.
fn reader_starts(part: &Part) -> Vec<(Process, usize)> {
    let readers = part.logs().filter(|log| crate::is_reader(log.id));
    readers
        .filter_map(|log| {
            let reader = Process::of(log.clone());
            let start = match reader.window_start() {
                None => 0,
                Some(_) => reader.place(start_points(log).first()?.get())?,
            };
            Some((reader, start))
        })
        .collect()
}

/// Core's root parts a replay may start at after `base`.
fn core_points(part: &Part, base: Option<NonZeroU64>) -> Vec<NonZeroU64> {
    let mut points = start_points(part.core());
    points.retain(|point| base.is_none_or(|base| *point > base));
    points
}

/// What a replay from a root part has that the base's has not, if anything.
type Found = Result<(), String>;

/// Each reader's root parts a replay may start at after its base: its
/// start, or for a wrapped log its oldest such part.
#[must_use]
pub fn reader_points(part: &Part) -> Vec<(LogId, NonZeroU64)> {
    let mut points = Vec::new();
    for log in part.logs() {
        if !crate::is_reader(log.id) {
            continue;
        }
        let each = points_after_base(log).into_iter();
        points.extend(each.map(|point| (log.id, point)));
    }
    points
}

/// The root parts of a reader's log, `log`, that [`reader_points`] has.
fn points_after_base(log: &Log) -> Vec<NonZeroU64> {
    let mut points = start_points(log);
    if log.lacks.is_some() && !points.is_empty() {
        points.remove(0);
    }
    points
}

/// Reads back every item a thread of a reader in `part` handed its root,
/// as the replay does to deliver one from its recorded content: each must
/// write as its line holds it. Gives how many it read.
///
/// # Errors
///
/// The first line that does not.
pub fn items_read_back(part: &Part) -> Result<usize, String> {
    let mut read: usize = 0;
    for log in part.logs() {
        if !crate::is_reader(log.id) {
            continue;
        }
        let process = Process::of(log.clone());
        let main = process.named(threads::MAIN);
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
pub(crate) fn from(base: Option<NonZeroU64>) -> Options {
    Options {
        core_from: base,
        readers_from: ReadersFrom::Oldest,
        ..Options::default()
    }
}

/// The replay of `part` as `options` say.
fn run(part: &Part, options: Options) -> Result<Replayed, String> {
    replay_with(part.clone(), options).map_err(|unloaded: Unloaded| unloaded.to_string())
}

#[cfg(test)]
mod tests {
    use std::num::{NonZeroU32, NonZeroU64};

    use verbatim_recording::ids::LogId;

    use verbatim_protocol::speech::SpeechAsk;

    use super::{Replayed, Restores, restored_alike};
    use crate::core::Spoken;
    use crate::judge::{Judge, Lack};

    /// What a second replay does otherwise, given Core's log.
    type Differs = fn(&mut Replayed, LogId);

    /// A replay that said one thing, listed nothing, went on past Core's start and
    /// restored Core once.
    fn replayed() -> Replayed {
        Replayed {
            spoken_at: vec![0],
            spoken: vec![Spoken::Asked(SpeechAsk::StopAllSpeech)],
            recorded: Vec::new(),
            judge: Judge::default(),
            answered: Vec::new(),
            start_ended: true,
            restored: 1,
            speech_restored: 0,
            readers_restored: 0,
            readers_from_recorded: 0,
        }
    }

    /// The restored replay is the second of its recording, so one that says,
    /// answers, misses, departs or stops at a log's end otherwise than the plain
    /// one fails, which a replay that is not repeatable does too; one alike passes.
    /// One that restored Core nowhere fails too, but not where Core never went on past
    /// its start.
    #[test]
    fn a_restored_replay_that_differs_from_the_plain_one_in_anything_fails() {
        let restores = Restores {
            core: 1,
            speech: 0,
            readers: 0,
        };
        assert_eq!(restored_alike(&replayed(), &replayed()), Ok(restores));
        let core = LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        };
        let differs: [(&str, Differs); 6] = [
            ("said", |replayed, _| replayed.spoken.clear()),
            ("answered", |replayed, _| {
                replayed
                    .answered
                    .push((NonZeroU64::MIN.get(), String::new()));
            }),
            ("a miss", |replayed, of| replayed.judge.wrong(&of, "a miss")),
            ("a departure", |replayed, of| {
                replayed.judge.differs(&of, "a departure");
            }),
            ("Clock", |replayed, of| {
                replayed.judge.ends(&of, Lack::Clock);
            }),
            ("restored Core nowhere", |replayed, _| replayed.restored = 0),
        ];
        for (what, differ) in differs {
            let mut second = replayed();
            differ(&mut second, core);
            let why = restored_alike(&replayed(), &second).unwrap_err();
            assert!(why.contains(what), "{what}: {why}");
        }
        let unstarted = || Replayed {
            start_ended: false,
            restored: 0,
            ..replayed()
        };
        let nowhere = Restores {
            core: 0,
            ..restores
        };
        assert_eq!(restored_alike(&unstarted(), &unstarted()), Ok(nowhere));
    }
}
