//! Core's crash dumps: the worker that writes them, their names, and how many
//! are kept. At a Core's end that warrants one, the guardian writes its
//! minidump, `core-<UTC time>-<pid>-<n>-<reason>.dmp`, and a dump of Core's
//! trace's section beside it under the same name
//! (`docs/design/trace.md`, "4. Dumps"), the minidump first. In a recorded
//! run the minidump goes into the recording's folder instead, named by
//! `CrashDump` and never counted or deleted, and there is no trace.

use std::convert::Infallible;
use std::io;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use verbatim_log::{self as log, Category};
use verbatim_process::crash::{CrashRecord, Snapshot};
use verbatim_process::recording::dump::{self, DumpName, Kind, ToCopy, Writers};
use verbatim_process::recording::trace::Traced;
use verbatim_process::scheduling::ThreadPriority;
use verbatim_protocol::peer::end::{CoreEnd, CoreExit};
use verbatim_recording::extra::{CrashDump, DumpReason, DumpedProcess};
use verbatim_win32::threads::MayBlock;

use super::Guardian;

/// How many dumps of Core are kept.
const DUMPS_KEPT: usize = verbatim_recording::dump::KEPT;

/// How long the guardian's exit waits for the dumps still being written,
/// each of which takes milliseconds
/// (`docs/design/crash-dumps.md`, "Measurements").
pub(super) const DUMPS_LIMIT: Duration = Duration::from_secs(30);

/// A snapshot of Core, kept until its minidump is written. Its clone of
/// Core's address space broke away from Core's job, so neither the
/// generation's wait nor its end touches it.
#[derive(Debug)]
pub(super) struct Minidump {
    snapshot: Snapshot,
    record: Option<CrashRecord>,
    reason: DumpReason,
}

/// What the guardian writes at a generation's end.
#[derive(Debug)]
pub(super) enum Dump {
    /// Into the dumps folder, which keeps the newest.
    Kept(KeptDump),
    /// Core's minidump, into the folder of the run's recording, under the
    /// name given there.
    Recorded {
        folder: PathBuf,
        name: CrashDump,
        minidump: Minidump,
    },
}

/// A dump for the dumps folder, under one name: Core's minidump, the section
/// of its trace, or both.
#[derive(Debug)]
pub(super) struct KeptDump {
    minidump: Option<Minidump>,
    trace: Option<Traced>,
    pid: NonZeroU32,
    /// The reason its name gives with no minidump: how Core ended.
    ended: &'static str,
}

impl Dump {
    /// The dump of the Core `pid` of `generation`, which `ended` says how it
    /// ended, in a run recorded into `recording` if it is: none when there
    /// is neither a minidump nor a trace to write.
    pub(super) fn of(
        (minidump, trace): (Option<Minidump>, Option<Traced>),
        (pid, generation): (NonZeroU32, NonZeroU32),
        ended: &'static str,
        recording: Option<&Path>,
    ) -> Option<Self> {
        match (recording, minidump, trace) {
            (Some(folder), Some(minidump), None) => Some(Self::Recorded {
                folder: folder.to_owned(),
                name: CrashDump::new(DumpedProcess::core(pid, generation), minidump.reason),
                minidump,
            }),
            (Some(_) | None, None, None) => None,
            // Its start gives a Core of a recorded run no section, since
            // its log is its trace.
            (Some(_), minidump, Some(trace)) => {
                log::defect!(
                    Category::Processes,
                    pid,
                    generation,
                    "a Core of a recorded run has a trace beside its log; the trace is not dumped"
                );
                drop(trace);
                Self::of((minidump, None), (pid, generation), ended, recording)
            }
            (None, minidump, trace) => Some(Self::Kept(KeptDump {
                minidump,
                trace,
                pid,
                ended,
            })),
        }
    }
}

impl KeptDump {
    /// Its name's reason: its minidump's, or how Core ended for a trace
    /// alone.
    fn reason(&self) -> &'static str {
        self.minidump
            .as_ref()
            .map_or(self.ended, |minidump| minidump.reason.word())
    }
}

/// How `exit` says Core ended, as a dump's name gives it: a fast fail's
/// code apart from any other crash, so no crash reads as a normal end.
pub(super) const fn exit_reason(exit: CoreExit) -> &'static str {
    match exit {
        CoreExit::Ended(end) => match end {
            CoreEnd::Stopped => "stopped",
            CoreEnd::Defect => "defect",
            CoreEnd::Panicked => "panicked",
            CoreEnd::StartFailed => "start-failed",
            CoreEnd::NoSpeech => "no-speech",
        },
        CoreExit::EndedByGuardian => "ended-by-guardian",
        CoreExit::Crashed(FAST_FAIL) => "fast-fail",
        CoreExit::Crashed(_) => "crashed",
        CoreExit::Unknown(_) => "unknown-end",
        CoreExit::Unread => "unread",
    }
}

/// The exit code of a fast fail, `STATUS_STACK_BUFFER_OVERRUN`, which
/// `__fastfail` ends a process with.
const FAST_FAIL: u32 = 0xC000_0409;

/// The one thread that writes Core's dumps, one at a time and in order,
/// since the debug help library's functions, `MiniDumpWriteDump` among them, are
/// single-threaded: it is started at the first dump and joined at the
/// guardian's exit, once the last dump sent to it is written.
#[derive(Debug)]
pub(super) enum DumpWorker {
    /// No dump has been asked for.
    Unstarted,
    /// It runs, writing each dump sent to it.
    Running {
        sender: Sender<Dump>,
        /// Closes as the thread ends.
        ended: Receiver<Infallible>,
        thread: JoinHandle<()>,
    },
}

impl DumpWorker {
    /// Sends `dump` to the worker, starting it at the first, on a
    /// low-priority thread; a worker that cannot start or that has ended is
    /// logged, with no dump.
    fn write(&mut self, folder: &Path, dump: Dump) {
        match self {
            Self::Running { sender, .. } => send_dump(sender, dump),
            Self::Unstarted => match spawn_dumps(folder) {
                Ok(running) => {
                    *self = running;
                    self.write(folder, dump);
                }
                Err(error) => {
                    log::defect!(
                        Category::Processes,
                        %error, "the dump thread could not start; no dump"
                    );
                }
            },
        }
    }

    /// Waits for every dump sent to be written, at most `limit`: a write
    /// that never returned would hold the guardian, and so the recording,
    /// which is sealed once the guardian has ended. One still being written
    /// is left to end with the process, its file cut short.
    pub(super) fn finish(self, limit: Duration) {
        let Self::Running {
            sender,
            ended,
            thread,
        } = self
        else {
            return;
        };
        drop(sender);
        match ended.recv_timeout(limit) {
            Err(RecvTimeoutError::Disconnected) => {
                if thread.join().is_err() {
                    log::defect!(Category::Processes, "the dump thread panicked");
                }
            }
            Err(RecvTimeoutError::Timeout) => log::defect!(
                Category::Processes,
                ?limit,
                "a dump was still being written at the limit; it is left unfinished"
            ),
            Ok(never) => match never {},
        }
    }
}

/// Starts the dump thread, on a low-priority thread, as its worker.
fn spawn_dumps(folder: &Path) -> io::Result<DumpWorker> {
    let (sender, receiver) = std::sync::mpsc::channel::<Dump>();
    let (ending, ended) = std::sync::mpsc::channel::<Infallible>();
    let folder = folder.to_owned();
    let thread = MayBlock::spawn("verbatim-guardian-dump", move |_| {
        // Dropped as the thread ends, however it does.
        let _ending = ending;
        verbatim_process::scheduling::prioritize_role("dump", ThreadPriority::BelowNormal);
        // The count of its dumps, which keeps their names apart.
        for (n, dump) in (0_u64..).zip(receiver) {
            match dump {
                Dump::Kept(dump) => write_dump(&folder, n, dump),
                Dump::Recorded {
                    folder,
                    name,
                    minidump,
                } => write_recorded(&folder, &name, minidump),
            }
        }
    })?;
    Ok(DumpWorker::Running {
        sender,
        ended,
        thread,
    })
}

/// Sends `dump` to the dump thread, logging one that has ended.
fn send_dump(sender: &Sender<Dump>, dump: Dump) {
    if sender.send(dump).is_err() {
        log::defect!(Category::Processes, "the dump thread has ended; no dump");
    }
}

impl Guardian<'_> {
    /// Sends a dump to the one low-priority dump thread, which writes it.
    pub(super) fn write_dump(&mut self, dump: Dump) {
        self.dumps.write(&self.options.dumps, dump);
    }
}

/// The minidump to write from what a snapshot of Core came to, or none at a
/// failure, logged.
pub(super) fn minidump(
    snapshot: Result<Snapshot, u32>,
    record: Option<CrashRecord>,
    reason: DumpReason,
) -> Option<Minidump> {
    match snapshot {
        Ok(snapshot) => Some(Minidump {
            snapshot,
            record,
            reason,
        }),
        Err(code) => {
            log::defect!(
                Category::Processes,
                code,
                "Core could not be snapshotted; no dump"
            );
            None
        }
    }
}

/// Writes `minidump` into the `folder` of the run's recording as `name`, as
/// a part renamed once it is whole. A part that stays says that a dump was
/// lost, and the seal lists it as unfinished.
fn write_recorded(folder: &Path, name: &CrashDump, minidump: Minidump) {
    let Minidump {
        snapshot, record, ..
    } = minidump;
    let part = folder.join(name.unfinished().to_string());
    let path = folder.join(name.to_string());
    let written = snapshot
        .write_dump(&part, record)
        .and_then(|()| std::fs::rename(&part, &path));
    match written {
        Ok(()) => log::info!(
            Category::Processes,
            path = %path.display(), "Core's dump was written beside its recording"
        ),
        Err(error) => log::defect!(
            Category::Processes,
            %error, path = %path.display(), "Core's dump could not be written beside its recording"
        ),
    }
}

/// Writes the thread's `n`th dump into `folder`, keeping the newest: its
/// minidump, then its trace's.
fn write_dump(folder: &Path, n: u64, dump: KeptDump) {
    if let Err(error) = std::fs::create_dir_all(folder) {
        log::error!(
            Category::Processes,
            %error, folder = %folder.display(), "the dumps folder could not be made; no dump"
        );
        return;
    }
    let name = DumpName::now(Kind::Core, dump.pid.get(), n, dump.reason());
    let KeptDump {
        minidump, trace, ..
    } = dump;
    if let Some(Minidump {
        snapshot, record, ..
    }) = minidump
    {
        prune(folder);
        let path = folder.join(format!("{}.dmp", name.as_str()));
        match snapshot.write_dump(&path, record) {
            Ok(()) => log::info!(
                Category::Processes,
                path = %path.display(), "Core's dump was written"
            ),
            Err(error) => {
                log::defect!(
                    Category::Processes,
                    %error, path = %path.display(), "Core's dump could not be written"
                );
            }
        }
    }
    if let Some(traced) = trace {
        let sections = [ToCopy {
            traced,
            ended: true,
        }];
        match dump::write(folder, &name, &sections, Writers::Alone) {
            Ok(path) => log::info!(
                Category::Processes,
                path = %path.display(), "Core's trace was dumped"
            ),
            Err(error) => log::warning!(
                Category::Processes,
                %error, "Core's trace could not be dumped"
            ),
        }
    }
}

/// Deletes the oldest dumps of Core, leaving room for one more within
/// [`DUMPS_KEPT`]; their names sort by time.
fn prune(folder: &Path) {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => {
            log::warning!(
                Category::Processes,
                %error, folder = %folder.display(), "the dumps folder could not be read; no old dump is deleted"
            );
            return;
        }
    };
    let mut dumps: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("core-")
                        && Path::new(name)
                            .extension()
                            .is_some_and(|extension| extension.eq_ignore_ascii_case("dmp"))
                })
        })
        .collect();
    dumps.sort();
    let surplus = dumps.len().saturating_sub(DUMPS_KEPT - 1);
    for old in dumps.into_iter().take(surplus) {
        if let Err(error) = std::fs::remove_file(&old) {
            log::warning!(
                Category::Processes,
                %error, path = %old.display(), "an old dump could not be deleted"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A worker whose thread runs `body`.
    fn worker(body: impl FnOnce() + Send + 'static) -> DumpWorker {
        let (sender, _receiver) = std::sync::mpsc::channel();
        let (ending, ended) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            let _ending = ending;
            body();
        });
        DumpWorker::Running {
            sender,
            ended,
            thread,
        }
    }

    /// The guardian's exit waits for a dump being written, and gives up one
    /// whose write never returns at the limit.
    #[test]
    fn a_write_that_never_returns_holds_the_exit_until_the_limit_alone() {
        let (written, was_written) = std::sync::mpsc::channel();
        worker(move || written.send(()).expect("the test waits")).finish(DUMPS_LIMIT);
        was_written.try_recv().expect("the write was waited for");

        let (release, held) = std::sync::mpsc::channel::<()>();
        let (left, has_left) = std::sync::mpsc::channel();
        let limit = Duration::from_millis(10);
        worker(move || {
            let _ = held.recv();
            left.send(()).expect("the test waits");
        })
        .finish(limit);
        assert!(has_left.try_recv().is_err(), "the write returned");
        drop(release);
        has_left.recv().expect("the thread ends");
    }
}
