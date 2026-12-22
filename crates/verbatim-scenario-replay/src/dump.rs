//! A dump of a traced run, loaded for the replay (`docs/design/trace.md`,
//! "5. Load and replay"): each section's log cut at the dump's common window
//! (`load_dump_folder`), Core's started at its newest root part a replay may
//! start at where its ring wrapped, and each wrapped reader likewise. A
//! reader whose section gives no log to start (it was not copied, its ring
//! does not load, its wrapped window holds no whole checkpoint, or it holds
//! no line though Core took a message from the reader) is left
//! out and named with its reason in [`Dump::not_run`], a miss; Core then
//! takes its messages from Core's own `receive` lines. A reader with no line
//! that Core took nothing from, and one Core took a message from that the
//! dump does not list, are named in [`Dump::passed_over`], no miss. Only Core's section
//! refuses the dump, since a crash dump must replay whatever became of an
//! unrelated outpost's.
//!
//! The one loader of a dump for the replay, which `whole::check_dump`
//! (run by `cargo xtask scenario replay <dump folder>` and the end-to-end
//! suite's `check dump`) and the guardian's checkpoint tests load dumps
//! through.

use std::collections::BTreeSet;
use std::fmt;
use std::num::NonZeroU64;
use std::path::Path;

use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Take};
use verbatim_recording::load::{Dumped, Folder, Log, Section, load_dump_folder, start_points};

use crate::parts::{Part, split};

/// A dump, loaded: the one part its logs are, with where the loader starts
/// each.
#[derive(Debug)]
pub struct Dump {
    /// The logs whose window replays: Core's, and each reader's that has a
    /// start point.
    pub part: Part,
    /// The root part the loader starts Core at; none for its start.
    pub core_from: Option<NonZeroU64>,
    /// Each reader's root part the loader starts it at, where its ring
    /// wrapped.
    pub wrapped: Vec<(LogId, NonZeroU64)>,
    /// Each reader the replay does not run, though the dump lists its
    /// section: a miss each.
    pub not_run: Vec<NotRun>,
    /// Each reader the replay lacks for a reason that is no fault of the
    /// dump's: no miss.
    pub passed_over: Vec<PassedOver>,
}

/// A reader of a dump the replay does not run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotRun {
    /// Its log.
    pub reader: LogId,
    /// Why.
    pub why: WhyNotRun,
}

/// Why the replay does not run a reader of a dump.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WhyNotRun {
    /// Its ring wrapped with no whole checkpoint in its window.
    NoWholeCheckpoint,
    /// Its section was not copied, for the reason the dump's writer gave.
    NotCopied(String),
    /// Its ring's file does not read or its image does not load, as the
    /// loader said.
    Rejected(String),
    /// Its section holds no line, though Core took a message from it.
    Took(NoLine),
}

/// Why a reader's copied section holds no line of its.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoLine {
    /// Its ring had not begun.
    NotBegun,
    /// No line of its window comes before the dump's cut.
    NothingBeforeCut,
}

impl fmt::Display for NoLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotBegun => "its ring had not begun",
            Self::NothingBeforeCut => "its ring holds no line before the dump's cut",
        })
    }
}

/// A reader the replay lacks for a reason that is no fault of the dump's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassedOver {
    /// Its log.
    pub reader: LogId,
    /// Why.
    pub why: WhyPassedOver,
}

/// Why a reader the replay lacks is no miss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhyPassedOver {
    /// Its section holds no line and Core took no message from it, as where
    /// it was starting as the dump was made.
    TookNothing(NoLine),
    /// Core took a message from it and the dump does not list it: it may
    /// have ended before the dump, and the guardian's dumps list no reader.
    NotListed,
}

impl fmt::Display for PassedOver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { reader, why } = self;
        match why {
            WhyPassedOver::TookNothing(no_line) => {
                write!(
                    f,
                    "{reader} is left out: {no_line}, and Core took no message from it"
                )
            }
            WhyPassedOver::NotListed => write!(
                f,
                "{reader} is left out: Core took a message from it, and the dump does not list it"
            ),
        }
    }
}

impl fmt::Display for NotRun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} was not run: ", self.reader)?;
        match &self.why {
            WhyNotRun::NoWholeCheckpoint => {
                f.write_str("its ring wrapped with no whole checkpoint in its window")
            }
            WhyNotRun::NotCopied(why) => write!(f, "its section was not copied: {why}"),
            WhyNotRun::Rejected(why) => write!(f, "its ring does not load: {why}"),
            WhyNotRun::Took(no_line) => {
                write!(f, "{no_line}, though Core took a message from it")
            }
        }
    }
}

impl Dump {
    /// Core's log.
    #[must_use]
    pub fn core(&self) -> &Log {
        self.part.core()
    }

    /// The oldest root part of Core's a replay may start at, where its ring
    /// wrapped: the checks' base, from which they reach every later one.
    /// None where its log holds its start.
    #[must_use]
    pub fn base(&self) -> Option<NonZeroU64> {
        self.core_from
            .and_then(|_| start_points(self.core()).first().copied())
    }

    /// The readers Core's thread took a message of, by Core's log.
    #[must_use]
    pub fn taken_from(&self) -> BTreeSet<LogId> {
        taken_from(self.core())
    }
}

/// The readers `core`'s thread took a message of, by its log.
fn taken_from(core: &Log) -> BTreeSet<LogId> {
    let taken: BTreeSet<NonZeroU64> = core
        .lines
        .iter()
        .filter_map(|line| {
            if let Kind::Take(Take::Line(number)) = &line.line.kind {
                Some(*number)
            } else {
                None
            }
        })
        .collect();
    core.lines
        .iter()
        .filter(|line| taken.contains(&line.n))
        .filter_map(|line| {
            if let Kind::Receive(receive) = &line.line.kind {
                Some(receive.at.pipe.child)
            } else {
                None
            }
        })
        .collect()
}

/// Loads the dump in `folder`.
///
/// # Errors
///
/// Its record does not read; Core's section was not copied, its ring does
/// not load, or it wrapped with no root part a replay may start at; or its
/// logs are not one Core's with its readers'.
pub fn load(folder: &Path) -> Result<Dump, String> {
    let sections = load_dump_folder(folder).map_err(|error| error.to_string())?;
    let (mut core_from, mut wrapped, mut not_run, mut logs) =
        (None, Vec::new(), Vec::new(), Vec::new());
    let listed: BTreeSet<LogId> = sections.iter().map(|(id, _)| *id).collect();
    let mut no_line = Vec::new();
    let mut left_out = |reader, why| not_run.push(NotRun { reader, why });
    for (id, section) in sections {
        let core = matches!(id, LogId::Core { .. });
        let dumped = match section {
            Section::Loaded(dumped) => *dumped,
            Section::NotBegun => {
                no_line.push((id, NoLine::NotBegun));
                continue;
            }
            Section::NothingBeforeCut => {
                no_line.push((id, NoLine::NothingBeforeCut));
                continue;
            }
            Section::Rejected(error) if core => return Err(format!("{id}'s ring: {error}")),
            Section::NotCopied(why) if core => {
                return Err(format!("{id}'s section was not copied: {why}"));
            }
            Section::Rejected(error) => {
                left_out(id, WhyNotRun::Rejected(error.to_string()));
                continue;
            }
            Section::NotCopied(why) => {
                left_out(id, WhyNotRun::NotCopied(why));
                continue;
            }
        };
        match dumped {
            Dumped::FromStart(log) => logs.push(log),
            Dumped::FromCheckpoint { log, start, .. } => {
                if core {
                    core_from = Some(start);
                } else {
                    wrapped.push((id, start));
                }
                logs.push(log);
            }
            Dumped::NoWholeCheckpoint { .. } if core => {
                return Err(
                    "Core's ring wrapped with no root part a replay may start at".to_owned(),
                );
            }
            Dumped::NoWholeCheckpoint { .. } => left_out(id, WhyNotRun::NoWholeCheckpoint),
        }
    }
    logs.sort_by_key(|log| log.id);
    let split = split(Folder { logs }).map_err(|error| error.to_string())?;
    if let Some(coreless) = split.coreless.first() {
        return Err(coreless.to_string());
    }
    let part = match <[Part; 1]>::try_from(split.parts) {
        Ok([part]) => part,
        Err(parts) => return Err(format!("a dump holds one Core, not {}", parts.len())),
    };
    let taken = taken_from(part.core());
    let mut passed_over = Vec::new();
    for (reader, no_line) in no_line {
        if taken.contains(&reader) {
            let why = WhyNotRun::Took(no_line);
            not_run.push(NotRun { reader, why });
        } else {
            let why = WhyPassedOver::TookNothing(no_line);
            passed_over.push(PassedOver { reader, why });
        }
    }
    passed_over.extend(taken.difference(&listed).map(|reader| PassedOver {
        reader: *reader,
        why: WhyPassedOver::NotListed,
    }));
    Ok(Dump {
        part,
        core_from,
        wrapped,
        not_run,
        passed_over,
    })
}

#[cfg(test)]
mod tests;
