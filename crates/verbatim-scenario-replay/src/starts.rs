//! Where each reader's replay starts (`docs/design/trace.md`, "Start
//! points and the one rule"): at its start, or at a whole checkpoint, its
//! root part and the parts it names. A thread with a part starts at its
//! part's line; a worker whose first job its root sent after its root part,
//! at its thread's first line, since the re-run root starts it and gives it
//! every job; any other worker, one abandoned before the root part, is
//! never re-run, since no root gives it its job again; every other thread,
//! the callbacks' and the event thread's, starts at the process's start
//! point, the last of the parts' lines. The replay runs a thread's turns
//! that begin after its start point, and none before.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use verbatim_reader_rules_rewrite::saved::{RootPart, Saved, ShellFacts};
use verbatim_recording::ids::{LogId, ThreadNo};
use verbatim_recording::line::{Checkpoint, Kind, Part, PartName, Take};

use crate::recording::{Process, ReaderThread, Role, Thread, taken};

/// Where each reader whose log a dump's ring wrapped starts; a reader
/// whose log holds its start starts there, unless [`ReadersFrom::At`]
/// names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReadersFrom {
    /// At its newest root part a replay may start at
    /// (`verbatim_recording::load::usable`), as the loader starts it.
    #[default]
    Newest,
    /// At its oldest such root part: the checks' base.
    Oldest,
    /// The reader of the log at the root part numbered so, which the log
    /// must hold and a replay may start at; the others as [`Self::Oldest`].
    At(LogId, NonZeroU64),
}

/// Which of a thread's turns the replay runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadStart {
    /// Those that begin at the line at this place, or after it.
    At(usize),
    /// None: an abandoned worker's, whose late answer is delivered from its
    /// recorded content.
    Never,
}

impl ThreadStart {
    /// Whether the replay runs the turn the line at `began` begins.
    #[must_use]
    pub const fn runs(self, began: usize) -> bool {
        match self {
            Self::At(start) => began >= start,
            Self::Never => false,
        }
    }
}

/// A reader's start at a whole checkpoint.
#[derive(Debug)]
pub(crate) struct ReaderStart {
    /// The place of its root part.
    pub(crate) root: usize,
    /// The root's saved form.
    pub(crate) saved: Saved,
    /// Its shell's facts at the root part.
    pub(crate) shell: ShellFacts,
    /// Each part the root part names, with its line's place and its
    /// saved form.
    pub(crate) parts: Vec<(PartName, usize, Saved)>,
    /// Each thread that does not start at the process's start point, with
    /// its own.
    threads: BTreeMap<ThreadNo, ThreadStart>,
    /// The process's start point: the place of the last of its parts.
    pub(crate) process: usize,
}

/// How a reader's replay starts, when not at its start.
#[derive(Debug)]
pub(crate) enum ReaderFrom {
    /// At a whole checkpoint.
    Checkpoint(Box<ReaderStart>),
    /// Not at all, for the reason given, which the replay lists as a miss:
    /// its log is wrapped with no root part a replay may start at, or the
    /// one asked for is not one.
    Unrun(String),
}

impl ReaderStart {
    /// The start at the root part at `root` in `process`'s lines, with
    /// the parts it names, each the first of its name after it.
    ///
    /// # Errors
    ///
    /// Why it is not a reader's whole checkpoint.
    pub(crate) fn of(process: &Process, root: usize) -> Result<Self, String> {
        let Some(Kind::Checkpoint(Checkpoint {
            part: Part::Root { parts, state, .. },
            ..
        })) = process.lines.get(root).map(|line| &line.kind)
        else {
            return Err(format!("no root part at place {root}"));
        };
        let read = serde_json::from_str::<RootPart<'_>>(state.text())
            .map_err(|error| format!("its root part does not read: {error}"))?;
        let thread = |place: usize| {
            process
                .thread_of(place)
                .ok_or_else(|| format!("the part at place {place} is on no thread"))
        };
        let mut threads = BTreeMap::from([(thread(root)?, ThreadStart::At(root))]);
        let mut found = Vec::new();
        let mut process_start = root;
        for name in parts {
            let place = process
                .lines
                .iter()
                .enumerate()
                .skip(root.saturating_add(1))
                .take_while(|(_, line)| !is_root_part(&line.kind))
                .find_map(|(place, line)| {
                    if let Kind::Checkpoint(checkpoint) = &line.kind
                        && checkpoint.part.name() == Some(*name)
                    {
                        Some((place, part_state(&checkpoint.part)?))
                    } else {
                        None
                    }
                });
            let Some((place, state)) = place else {
                return Err(format!("its part {name:?} is not written after it"));
            };
            threads.insert(thread(place)?, ThreadStart::At(place));
            process_start = process_start.max(place);
            found.push((*name, place, Saved::from_text(state.to_owned())));
        }
        for (number, thread) in &process.threads {
            if matches!(thread.role, Role::Reader(ReaderThread::Worker(_))) {
                // A worker with a part has its start already.
                threads
                    .entry(*number)
                    .or_insert_with(|| unnamed_worker(process, thread, root));
            }
        }
        Ok(Self {
            root,
            saved: read.saved(),
            shell: read.shell,
            parts: found,
            threads,
            process: process_start,
        })
    }

    /// The start point of `thread`: its own, or the process's.
    #[cfg(test)]
    pub(crate) fn of_thread(&self, thread: ThreadNo) -> ThreadStart {
        let own = self.threads.get(&thread).copied();
        own.unwrap_or(ThreadStart::At(self.process))
    }

    /// Each thread with a start point of its own, with its place.
    pub(crate) fn threads(&self) -> BTreeMap<ThreadNo, ThreadStart> {
        self.threads.clone()
    }
}

/// Where a worker's `thread` with no part of the root part at `root` starts:
/// at its first line when its first job was sent after the root part, by the
/// root the replay re-runs. One whose thread's first held line is not its
/// `thread` line took lines before the window, which holds the root part,
/// and one whose first job's `send` the window lost was given it before; both
/// were abandoned before the root part, as one is whose first job came
/// before it, whenever its thread took it.
fn unnamed_worker(process: &Process, thread: &Thread, root: usize) -> ThreadStart {
    let kind = |place: &usize| process.lines.get(*place).map(|line| &line.kind);
    let Some(first) = thread.lines.first() else {
        return ThreadStart::Never;
    };
    if !matches!(kind(first), Some(Kind::Thread(_))) {
        return ThreadStart::Never;
    }
    let mut takes = thread.lines.iter().filter_map(|place| taken(kind(place)?));
    let sent = match takes.next() {
        Some(Take::Line(sent)) => process.place(sent.get()),
        Some(_) | None => None,
    };
    match sent {
        Some(sent) if sent > root => ThreadStart::At(*first),
        Some(_) | None => ThreadStart::Never,
    }
}

/// Where the reader `process`, whose usable root parts are `points`,
/// starts as `from` says: none for its start.
pub(crate) fn reader_from(
    process: &Process,
    points: &[NonZeroU64],
    from: ReadersFrom,
) -> Option<ReaderFrom> {
    let named = match from {
        ReadersFrom::At(log, point) if log == process.id => Some(point),
        ReadersFrom::At(..) | ReadersFrom::Newest | ReadersFrom::Oldest => None,
    };
    let point = match named {
        Some(point) => Some(point),
        // A whole log replays from its start.
        None if process.window_start().is_none() => return None,
        None => match from {
            ReadersFrom::Newest => points.last().copied(),
            ReadersFrom::Oldest | ReadersFrom::At(..) => points.first().copied(),
        },
    };
    let Some(point) = point else {
        return Some(ReaderFrom::Unrun(
            "its log is wrapped and holds no root part a replay may start at".to_owned(),
        ));
    };
    if !points.contains(&point) {
        return Some(ReaderFrom::Unrun(format!(
            "its root part {point} is not one a replay may start at"
        )));
    }
    let started = process
        .place(point.get())
        .ok_or_else(|| format!("its log holds no line {point}"))
        .and_then(|root| ReaderStart::of(process, root));
    Some(match started {
        Ok(start) => ReaderFrom::Checkpoint(Box::new(start)),
        Err(why) => ReaderFrom::Unrun(format!("its root part {point}: {why}")),
    })
}

/// A part's saved form, as its line holds it; none for a root part.
fn part_state(part: &Part) -> Option<&str> {
    match part {
        Part::Worker { state, .. } | Part::Registrations { state } => Some(state.text()),
        Part::Root { .. } => None,
    }
}

/// Whether a line of `kind` is a root part.
const fn is_root_part(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Checkpoint(Checkpoint {
            part: Part::Root { .. },
            ..
        })
    )
}
