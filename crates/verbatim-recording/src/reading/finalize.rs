//! Finalizing a recording's logs once their processes ended: the last lines of
//! each, a `cut` where it is short and an `end` with its process's exit code
//! ([`last_lines`]), and what the logs tell of each other's processes, which it
//! takes ([`Told`]), so which of them are not whole ([`not_whole`]). No log's file is changed, so a finalizing that ended half way
//! runs again.

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU64};

use crate::ids::{LogId, ObjectId, ReaderRole};
use crate::line::{
    Cut, End, Exit, ExitLine, GenerationLine, Got, Kind, Line, Origin, Returned, Sent, StopWhy,
    Stopped, Typed,
};
use crate::load::{Ending, Folder, Log, Numbered};
use verbatim_windows_calls::api::{Call, ProcessCall};

/// A log of a recording.
#[derive(Clone, Debug, PartialEq)]
pub struct Recorded {
    /// Its lines.
    pub log: Log,
    /// Why it ends before its process did, in words; none for a whole one.
    pub short: Option<String>,
}

/// Adds the last lines of `recorded`, whose process ended with `exit`, at `now`
/// on the run's clock: `end`, which says how the log's recording ended, with its
/// process or at a stop, after a `cut` where it ended early.
///
/// One whose log says that it quit did not run on, though the stop came as it
/// quit. One that ended with code 0 quit, which its log says last: a whole log that
/// does not is of a process that another program ended, and is short.
#[must_use]
pub fn finalize(recorded: Recorded, exit: Exit, now: u64) -> Recorded {
    let Recorded { mut log, short } = recorded;
    let last = log.lines.last();
    let n = last.map_or(NonZeroU64::MIN, |last| last.n);
    let stopped = last.and_then(|last| {
        if let Kind::Stopped(Stopped { why }) = &last.line.kind {
            Some(why)
        } else {
            None
        }
    });
    let (lines, exit, short) = last_lines((log.id, n, stopped), short, exit, now);
    log.lines.extend(lines);
    log.ending = Ending::Finalized { exit };
    Recorded { log, short }
}

/// The lines [`finalize`] adds to the log `id`, whose last line is numbered `last`
/// and says why it `stopped`, where it does, with its exit and why it is short.
#[must_use]
pub fn last_lines(
    (id, last, stopped): (LogId, NonZeroU64, Option<&StopWhy>),
    short: Option<String>,
    exit: Exit,
    now: u64,
) -> (Vec<Numbered>, Exit, Option<String>) {
    let exit = match exit {
        Exit::RanOn if stopped == Some(&StopWhy::Quit) => Exit::Unknown,
        exit @ (Exit::Code(_) | Exit::Unknown | Exit::RanOn) => exit,
    };
    let short = short.or_else(|| {
        (exit == Exit::Code(0) && stopped.is_none())
            .then(|| "its process ended with code 0, and no line says that it quit".to_owned())
    });
    let cut = short.clone().map(|why| Kind::Cut(Cut { why }));
    let mut n = last;
    let lines = cut
        .into_iter()
        .chain([Kind::End(End { exit })])
        .map(|kind| {
            n = n.saturating_add(1);
            let line = Line {
                p: id,
                th: Origin::Finalizer,
                t: now,
                kind,
            };
            Numbered { n, line }
        });
    (lines.collect(), exit, short)
}

/// What a recording's logs tell of its processes, taken a line at a time: those
/// that were started, and the exit codes they hold.
#[derive(Debug, Default)]
pub struct Told {
    started: BTreeSet<LogId>,
    codes: BTreeMap<(NonZeroU32, u64), u32>,
    /// Each Core's process calls not yet answered, by their lines' numbers.
    calls: BTreeMap<(LogId, NonZeroU64), ProcessCall>,
    /// Each process a Core opened: its id, and its creation time once read.
    opened: BTreeMap<(LogId, ObjectId), (NonZeroU32, Option<u64>)>,
}

impl Told {
    /// What `logs` tell.
    #[must_use]
    pub fn of<'a>(logs: impl Iterator<Item = &'a Log>) -> Self {
        let mut told = Self::default();
        logs.flat_map(|log| &log.lines)
            .for_each(|line| told.line(line));
        told
    }

    /// Every process the logs say was started, by the log it writes: the guardian,
    /// each Core its `generation` lines start, and each reader whose launch a Core's
    /// log tells ([`launched`]) or that Core wrote a message to. A start in mid-run
    /// tells each reader that runs that it records, a line of Core's whether or not
    /// the reader's pipe takes it, so one that ended before it recorded is named too.
    pub fn started(&self) -> impl Iterator<Item = LogId> {
        [LogId::Guardian]
            .into_iter()
            .chain(self.started.iter().copied())
    }

    /// The exit codes the logs hold, by process id and creation time, so that a
    /// reused id is never taken for another process: the guardian's `exit`
    /// lines for Core and the processes left at a generation's end, and Core's
    /// own reads of its readers' exits, each the `open` of a process by its id
    /// followed by the `created` and `exit_code` calls on the process it
    /// opened. A code or creation
    /// time whose read failed is no code: that process's end stays unknown.
    #[must_use]
    pub const fn exit_codes(&self) -> &BTreeMap<(NonZeroU32, u64), u32> {
        &self.codes
    }

    /// Takes what `log` tells too.
    pub fn join(&mut self, log: Self) {
        self.started.extend(log.started);
        self.codes.extend(log.codes);
    }

    /// Takes the next line of a log.
    pub fn line(&mut self, Numbered { n, line }: &Numbered) {
        match (line.p, &line.kind) {
            (LogId::Guardian, &Kind::Generation(GenerationLine::Start { n, pid, .. })) => {
                self.started.insert(LogId::Core { pid, generation: n });
            }
            (
                LogId::Guardian,
                &Kind::Exit(ExitLine {
                    pid,
                    created: Got::Read(created),
                    code: Got::Read(code),
                }),
            ) => {
                self.codes.insert((pid, created), code);
            }
            (LogId::Core { generation, .. }, Kind::Send(Sent::Hand { item, .. })) => {
                self.started.extend(launched(generation, item.text()));
            }
            (LogId::Core { .. }, Kind::Send(Sent::Pipe(at))) => {
                self.started.insert(at.pipe.child);
            }
            (LogId::Core { .. }, Kind::Typed(Typed(Call::Process(call)))) => {
                self.calls.insert((line.p, *n), call.clone());
            }
            (LogId::Core { .. }, Kind::Returned(Returned { call, answer })) => {
                if let Some(call) = self.calls.remove(&(line.p, *call)) {
                    self.answered(line.p, &call, answer.text());
                }
            }
            _ => {}
        }
    }

    /// Takes the answer `text` to the process call `call` of `core`.
    fn answered(&mut self, core: LogId, call: &ProcessCall, text: &str) {
        match call {
            ProcessCall::Open { pid } => {
                if let Ok(Ok(process)) = serde_json::from_str::<Result<ObjectId, i32>>(text) {
                    let pid = NonZeroU32::from(*pid);
                    self.opened.insert((core, process), (pid, None));
                }
            }
            ProcessCall::Created { process } => {
                if let (Some((_, created)), Ok(Ok(at))) = (
                    self.opened.get_mut(&(core, *process)),
                    serde_json::from_str::<Result<u64, i32>>(text),
                ) {
                    *created = Some(at);
                }
            }
            ProcessCall::ExitCode { process } => {
                if let (Some(&(pid, Some(created))), Ok(Ok(code))) = (
                    self.opened.get(&(core, *process)),
                    serde_json::from_str::<Result<u32, i32>>(text),
                ) {
                    self.codes.insert((pid, created), code);
                }
            }
            ProcessCall::Image { .. }
            | ProcessCall::HasExited { .. }
            | ProcessCall::Integrity { .. } => {}
        }
    }
}

/// A log that its recording does not hold whole, up to its process's end or the
/// recording's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotWhole {
    /// It ends before that, as its `cut` line says, with why.
    Cut(LogId, String),
    /// Nothing says how it ended, which no sealed recording holds.
    Unfinalized(LogId),
    /// It is not there, though another log says that its process was started, or it is
    /// the guardian's.
    Missing(LogId),
}

impl std::fmt::Display for NotWhole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cut(log, why) => write!(f, "{log} is cut before its process's end: {why}"),
            Self::Unfinalized(log) => write!(f, "{log} does not say how it ended"),
            Self::Missing(log) => write!(f, "it holds no log of {log}"),
        }
    }
}

/// Each log that `folder` does not hold whole, those it holds first. A replay judges
/// each process by its own log and never asks how it ended, so it finds none of these.
#[must_use]
pub fn not_whole(folder: &Folder) -> Vec<NotWhole> {
    let short = folder.logs.iter().filter_map(|log| {
        let cut = log.lines.iter().find_map(|line| {
            if let Kind::Cut(Cut { why }) = &line.line.kind {
                Some(NotWhole::Cut(log.id, why.clone()))
            } else {
                None
            }
        });
        let unfinalized = log.ending == Ending::Unfinalized;
        cut.or_else(|| unfinalized.then_some(NotWhole::Unfinalized(log.id)))
    });
    let told = Told::of(folder.logs.iter());
    let missing = |id: &LogId| !folder.logs.iter().any(|log| log.id == *id);
    let missing = told.started().filter(missing).map(NotWhole::Missing);
    short.chain(missing).collect()
}

/// The reader whose launch the hand-off `text` tells the Core of `generation`
/// of, if it is such a hand-off: what of `Item::Launched` and its
/// `LaunchedChild`, in `verbatim-core-shell-logic`, names the log. A test there
/// holds the two together.
#[must_use]
pub fn launched(generation: NonZeroU32, text: &str) -> Option<LogId> {
    #[derive(serde::Deserialize)]
    struct Item {
        #[serde(rename = "Launched")]
        launched: (NonZeroU64, Child),
    }
    #[derive(serde::Deserialize)]
    struct Child {
        pid: NonZeroU32,
        kind: Role,
    }
    #[derive(serde::Deserialize)]
    enum Role {
        Listener,
        Outpost,
    }
    let Item {
        launched: (peer, Child { pid, kind }),
    } = serde_json::from_str(text).ok()?;
    Some(LogId::Reader {
        role: match kind {
            Role::Listener => ReaderRole::Listener,
            Role::Outpost => ReaderRole::Outpost,
        },
        pid,
        generation,
        peer,
    })
}
