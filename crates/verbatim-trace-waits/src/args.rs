//! The command line: the trace, its one report and the processes it covers. A
//! report without what it is about, and an option no report has, are refused,
//! since the default report in their place would answer another question.

use std::path::PathBuf;

use crate::collect::LONG_BLOCKED_MS;
use crate::parse_clock;

/// How the program is run.
pub(super) const USAGE: &str = "usage: verbatim-trace-waits <trace.etl> [--by-name | --wakers <thread> | --stacks <thread> | --samples <thread> | --blocked <thread> [<shortest ms>] | --timeline <thread> <from> <to> | --schedule <from> <to>] [--symbols <folder>] [--symbol-server [--symbol-cache <folder>]] [process.exe ...], a <thread> being a thread name, <process.exe>:<thread name> or <process.exe>:#<thread id>, and <from> and <to> times of day, HH:MM:SS.ffffff";

/// What to report of the trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Report {
    /// Every thread of the processes.
    Threads,
    /// The same, totalled by process and thread name.
    ByName,
    /// Which threads woke a thread.
    Wakers(String),
    /// The stacks a thread was readied from.
    Stacks(String),
    /// A thread's CPU samples.
    Samples(String),
    /// A thread's blocked waits of `shortest_ms` or more.
    Blocked { thread: String, shortest_ms: i64 },
    /// What a thread did between two times of day.
    Timeline { thread: String, window: (i64, i64) },
    /// Every switch and readying between two times of day.
    Schedule { window: (i64, i64) },
}

impl Report {
    /// The thread it is about, if it is about one.
    pub(super) fn thread(&self) -> Option<&str> {
        match self {
            Self::Threads | Self::ByName | Self::Schedule { .. } => None,
            Self::Wakers(thread)
            | Self::Stacks(thread)
            | Self::Samples(thread)
            | Self::Blocked { thread, .. }
            | Self::Timeline { thread, .. } => Some(thread),
        }
    }
}

/// Where the functions' names come from besides the images' own folders.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct SymbolSources {
    /// Folders of PDBs.
    pub(super) folders: Vec<String>,
    /// Whether Microsoft's symbol server is asked.
    pub(super) server: bool,
    /// Where what it gives is kept, unless in the default folder.
    pub(super) cache: Option<PathBuf>,
}

/// The command line, read.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Asked {
    pub(super) trace: String,
    pub(super) report: Report,
    pub(super) symbols: SymbolSources,
    /// The processes named, lowercased; none for the default ones.
    pub(super) processes: Vec<String>,
}

impl Asked {
    /// Reads the arguments after the program's own name.
    ///
    /// # Errors
    ///
    /// What is missing or unknown.
    pub(super) fn parse(args: Vec<String>) -> Result<Self, String> {
        let mut args = args.into_iter().peekable();
        let trace = args
            .next_if(|arg| !arg.starts_with("--"))
            .ok_or("no trace was named")?;
        let mut report = None;
        let mut symbols = SymbolSources::default();
        let mut processes = Vec::new();
        while let Some(arg) = args.next() {
            // What follows `arg`, which another option never is.
            let mut value = |what: &str| {
                args.next_if(|next| !next.starts_with("--"))
                    .ok_or_else(|| format!("{arg} needs {what}"))
            };
            let asked = match arg.as_str() {
                "--symbols" => {
                    symbols.folders.push(value("a folder")?);
                    continue;
                }
                "--symbol-cache" => {
                    symbols.cache = Some(value("a folder")?.into());
                    continue;
                }
                "--symbol-server" => {
                    symbols.server = true;
                    continue;
                }
                "--by-name" => Report::ByName,
                "--wakers" => Report::Wakers(value("a thread")?),
                "--stacks" => Report::Stacks(value("a thread")?),
                "--samples" => Report::Samples(value("a thread")?),
                "--blocked" => {
                    let thread = value("a thread")?;
                    let shortest = args.next_if(|next| next.parse::<i64>().is_ok());
                    Report::Blocked {
                        thread,
                        shortest_ms: shortest
                            .and_then(|ms| ms.parse().ok())
                            .unwrap_or(LONG_BLOCKED_MS),
                    }
                }
                "--timeline" => Report::Timeline {
                    thread: value("a thread")?,
                    window: (clock_of(&value("a from")?)?, clock_of(&value("a to")?)?),
                },
                "--schedule" => Report::Schedule {
                    window: (clock_of(&value("a from")?)?, clock_of(&value("a to")?)?),
                },
                unknown if unknown.starts_with("--") => {
                    return Err(format!("there is no option {unknown}"));
                }
                process => {
                    processes.push(process.to_lowercase());
                    continue;
                }
            };
            if report.replace(asked).is_some() {
                return Err(format!("{arg} is a second report: one is given at a time"));
            }
        }
        Ok(Self {
            trace,
            report: report.unwrap_or(Report::Threads),
            symbols,
            processes,
        })
    }
}

/// A time of day the command line gives.
fn clock_of(text: &str) -> Result<i64, String> {
    parse_clock(text).ok_or_else(|| format!("{text} is no time of day, HH:MM:SS.ffffff"))
}
