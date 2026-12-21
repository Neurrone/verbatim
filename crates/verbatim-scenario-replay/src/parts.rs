//! A loaded recording split by the generation of each log's Core
//! ([`LogId::generation`]): each Core a recording holds ran with its own
//! settings, start values and readers, and nothing carries over from one to
//! the next, so each is replayed, and judged, by itself.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use verbatim_recording::ids::LogId;
use verbatim_recording::load::{Folder, Log};

/// One Core's part of a recording: its log, its readers' logs and the
/// guardian's, which outlives every Core, and nothing of another Core's.
/// Only [`split`] makes one.
///
/// ```compile_fail,E0451
/// # fn of(core: verbatim_recording::load::Log) {
/// verbatim_scenario_replay::parts::Part {
///     generation: std::num::NonZeroU32::MIN,
///     before: Vec::new(),
///     core,
///     after: Vec::new(),
/// };
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct Part {
    generation: NonZeroU32,
    /// The logs before Core's, in the loader's order, by which the replay
    /// orders turns of the same time.
    before: Vec<Log>,
    core: Log,
    /// The logs after Core's.
    after: Vec<Log>,
}

impl Part {
    /// The generation of its Core, by which the guardian numbers them.
    #[must_use]
    pub const fn generation(&self) -> NonZeroU32 {
        self.generation
    }

    /// Its Core's log.
    #[must_use]
    pub const fn core(&self) -> &Log {
        &self.core
    }

    /// Its logs, Core's among them, in the loader's order.
    pub fn logs(&self) -> impl Iterator<Item = &Log> {
        self.before
            .iter()
            .chain(std::iter::once(&self.core))
            .chain(&self.after)
    }

    /// Its logs, as [`Part::logs`] gives them, taken.
    pub(crate) fn into_logs(self) -> impl Iterator<Item = Log> {
        self.before
            .into_iter()
            .chain(std::iter::once(self.core))
            .chain(self.after)
    }
}

/// Readers whose Core's log the recording lacks, which no replay can run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coreless {
    /// The generation of the Core that is missing.
    pub generation: NonZeroU32,
    /// The readers.
    pub readers: Vec<LogId>,
}

impl std::fmt::Display for Coreless {
    /// The miss it is.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "miss: the recording holds no log of generation {}'s Core, but logs of its readers:",
            self.generation
        )?;
        for reader in &self.readers {
            write!(f, " {reader}")?;
        }
        Ok(())
    }
}

/// A recording's generations, in order.
#[derive(Clone, Debug)]
pub struct Split {
    /// Each Core's part.
    pub parts: Vec<Part>,
    /// Each generation whose readers have no Core's log.
    pub coreless: Vec<Coreless>,
}

/// Why a recording's logs are no whole number of Cores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsplit {
    /// It holds no Core.
    NoCore,
    /// It holds more than one Core of this generation, which the guardian
    /// never numbers alike.
    ManyCores(NonZeroU32),
}

impl std::fmt::Display for Unsplit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoCore => f.write_str("the recording holds no Core"),
            Self::ManyCores(generation) => {
                write!(
                    f,
                    "the recording holds two Cores of generation {generation}"
                )
            }
        }
    }
}

/// The recording `folder`, split by the generation of each log's Core, with
/// the guardian's log in each part.
///
/// # Errors
///
/// As [`Unsplit`] says.
pub fn split(folder: Folder) -> Result<Split, Unsplit> {
    let mut guardians = Vec::new();
    let mut generations: BTreeMap<NonZeroU32, Vec<Log>> = BTreeMap::new();
    for log in folder.logs {
        match log.id {
            LogId::Guardian => guardians.push(log),
            LogId::Core { generation, .. } | LogId::Reader { generation, .. } => {
                generations.entry(generation).or_default().push(log);
            }
        }
    }
    let (mut parts, mut coreless) = (Vec::new(), Vec::new());
    for (generation, logs) in generations {
        let (mut before, mut core, mut after) = (guardians.clone(), None, Vec::new());
        for log in logs {
            match (log.id, &core) {
                (LogId::Core { .. }, None) => core = Some(log),
                (LogId::Core { .. }, Some(_)) => return Err(Unsplit::ManyCores(generation)),
                (LogId::Guardian | LogId::Reader { .. }, None) => before.push(log),
                (LogId::Guardian | LogId::Reader { .. }, Some(_)) => after.push(log),
            }
        }
        match core {
            Some(core) => parts.push(Part {
                generation,
                before,
                core,
                after,
            }),
            None => coreless.push(Coreless {
                generation,
                readers: before
                    .iter()
                    .map(|log| log.id)
                    .filter(|id| matches!(id, LogId::Reader { .. }))
                    .collect(),
            }),
        }
    }
    if parts.is_empty() {
        return Err(Unsplit::NoCore);
    }
    Ok(Split { parts, coreless })
}

#[cfg(test)]
mod tests;
