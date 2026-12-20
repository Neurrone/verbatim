//! Core's crash dumps: the worker that writes them, their names, and how many
//! are kept. At a Core's end that warrants one, the guardian writes its
//! minidump, `core-<UTC time>-<pid>-<reason>.dmp`, and a dump of Core's
//! trace's section beside it under the same name
//! (`docs/design/trace.md`, "4. Dumps"), the minidump first.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;

use verbatim_log::{self as log, Category};
use verbatim_process::guardian::job::ProcessHandle;
use verbatim_process::guardian::page::CrashRecord;
use verbatim_process::guardian::snapshot::Snapshot;
use verbatim_process::recording::dump::{self, DumpName, Kind, ToCopy, Writers};
use verbatim_process::recording::trace::Traced;
use verbatim_process::scheduling::ThreadPriority;
use verbatim_win32::threads::MayBlock;

use super::Guardian;

/// How many dumps of Core are kept.
const DUMPS_KEPT: usize = verbatim_recording::dump::KEPT;

/// A snapshot of Core, kept until its minidump is written. Its clone of
/// Core's address space broke away from Core's job, so neither the
/// generation's wait nor its end touches it.
#[derive(Debug)]
pub(super) struct Minidump {
    snapshot: Snapshot,
    record: Option<CrashRecord>,
    reason: &'static str,
}

/// What the guardian writes at a generation's end, under one name: Core's
/// minidump, the section of its trace, or both.
#[derive(Debug)]
pub(super) struct Dump {
    minidump: Option<Minidump>,
    trace: Option<Traced>,
    pid: u32,
}

impl Dump {
    /// The dump of the Core `pid`: none when there is neither a minidump
    /// nor a trace to write.
    pub(super) fn of(minidump: Option<Minidump>, trace: Option<Traced>, pid: u32) -> Option<Self> {
        (minidump.is_some() || trace.is_some()).then_some(Self {
            minidump,
            trace,
            pid,
        })
    }

    /// Its name's reason: its minidump's, or `ended` for a trace alone.
    fn reason(&self) -> &'static str {
        self.minidump
            .as_ref()
            .map_or("ended", |minidump| minidump.reason)
    }
}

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
                Ok((sender, thread)) => {
                    send_dump(&sender, dump);
                    *self = Self::Running { sender, thread };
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

    /// Waits for every dump sent to be written.
    pub(super) fn finish(self) {
        match self {
            Self::Unstarted => {}
            Self::Running { sender, thread } => {
                drop(sender);
                if thread.join().is_err() {
                    log::defect!(Category::Processes, "the dump thread panicked");
                }
            }
        }
    }
}

/// Starts the dump thread, on a low-priority thread, giving its sender.
fn spawn_dumps(folder: &Path) -> io::Result<(Sender<Dump>, JoinHandle<()>)> {
    let (sender, receiver) = std::sync::mpsc::channel::<Dump>();
    let folder = folder.to_owned();
    let thread = MayBlock::spawn("verbatim-guardian-dump", move |_| {
        verbatim_process::scheduling::prioritize_role("dump", ThreadPriority::BelowNormal);
        for dump in receiver {
            write_dump(&folder, dump);
        }
    })?;
    Ok((sender, thread))
}

/// Sends `dump` to the dump thread, logging one that has ended.
fn send_dump(sender: &Sender<Dump>, dump: Dump) {
    if sender.send(dump).is_err() {
        log::defect!(Category::Processes, "the dump thread has ended; no dump");
    }
}

impl Guardian<'_> {
    /// Sends a dump to the one low-priority dump thread, which writes it,
    /// the 10 newest kept.
    pub(super) fn write_dump(&mut self, dump: Dump) {
        self.dumps.write(&self.options.dumps, dump);
    }
}

/// Snapshots Core, giving the minidump to write, or none at a failure,
/// logged.
pub(super) fn snapshot(
    (process, pid): (&ProcessHandle, u32),
    record: Option<CrashRecord>,
    reason: &'static str,
) -> Option<Minidump> {
    match Snapshot::capture(process, pid) {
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

/// Writes a dump into `folder`, keeping the newest: its minidump, then its
/// trace's.
fn write_dump(folder: &Path, dump: Dump) {
    if let Err(error) = std::fs::create_dir_all(folder) {
        log::error!(
            Category::Processes,
            %error, folder = %folder.display(), "the dumps folder could not be made; no dump"
        );
        return;
    }
    // Core's pid keeps apart the dumps of Cores that end within one
    // millisecond.
    let name = DumpName::now(Kind::Core, dump.pid, dump.reason());
    let Dump {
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
