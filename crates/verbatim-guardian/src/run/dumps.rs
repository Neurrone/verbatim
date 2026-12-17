//! Core's crash dumps: the worker that writes them, their names, and how many
//! are kept.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;

use verbatim_log::{self as log, Category};
use verbatim_process::guardian::job::ProcessHandle;
use verbatim_process::guardian::page::CrashRecord;
use verbatim_process::guardian::snapshot::Snapshot;
use verbatim_process::scheduling::ThreadPriority;
use verbatim_win32::threads::MayBlock;

use super::Guardian;

/// How many dumps of Core are kept (section 9).
const DUMPS_KEPT: usize = 10;

/// A snapshot of Core, kept until its dump is written. Its clone of Core's
/// address space broke away from Core's job, so neither the generation's
/// wait nor its end touches it.
#[derive(Debug)]
pub(super) struct Dump {
    snapshot: Snapshot,
    record: Option<CrashRecord>,
    reason: &'static str,
    pid: u32,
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
    /// Writes a dump on a short-lived low-priority thread, the 10 newest
    /// kept.
    pub(super) fn write_dump(&mut self, dump: Dump) {
        self.dumps.write(&self.options.dumps, dump);
    }
}

/// Snapshots Core, giving the dump to write, or none at a failure, logged.
pub(super) fn snapshot(
    (process, pid): (&ProcessHandle, u32),
    record: Option<CrashRecord>,
    reason: &'static str,
) -> Option<Dump> {
    match Snapshot::capture(process, pid) {
        Ok(snapshot) => Some(Dump {
            snapshot,
            record,
            reason,
            pid,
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

/// Writes a dump into `folder`, keeping the newest.
fn write_dump(folder: &Path, dump: Dump) {
    if let Err(error) = std::fs::create_dir_all(folder) {
        log::error!(
            Category::Processes,
            %error, folder = %folder.display(), "the dumps folder could not be made; no dump"
        );
        return;
    }
    prune(folder);
    // Core's pid keeps apart the dumps of Cores that end within one
    // millisecond.
    let path = folder.join(format!(
        "core-{}-{}-{}.dmp",
        utc_now(),
        dump.pid,
        dump.reason
    ));
    let Dump {
        snapshot, record, ..
    } = dump;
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

/// The time now in UTC, as `YYYYMMDDTHHMMSS.mmmZ`, which sorts by time;
/// a clock before 1970 is logged and reads as 1970, the dump still
/// written, its pid keeping it apart.
fn utc_now() -> String {
    let (seconds, millis) = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
    {
        Ok(since) => (since.as_secs(), since.subsec_millis()),
        Err(before) => {
            log::warning!(
                Category::Processes,
                by = ?before.duration(), "the clock is before 1970; the dump's name reads 1970"
            );
            (0, 0)
        }
    };
    let days = seconds / 86_400;
    let rest = seconds % 86_400;
    let (year, month, day) = civil(days);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}.{millis:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The calendar date of a day count since 1970-01-01, after Howard
/// Hinnant's `civil_from_days`.
///
/// Every operation saturates; none can reach a bound for a day count of
/// this era.
const fn civil(days: u64) -> (u64, u64, u64) {
    let shifted = days.saturating_add(719_468);
    let era = shifted.wrapping_div(146_097);
    let of_era = shifted.saturating_sub(era.saturating_mul(146_097));
    let year_of_era = of_era
        .saturating_sub(of_era.wrapping_div(1460))
        .saturating_add(of_era.wrapping_div(36_524))
        .saturating_sub(of_era.wrapping_div(146_096))
        .wrapping_div(365);
    let day_of_year = of_era.saturating_sub(
        year_of_era
            .saturating_mul(365)
            .saturating_add(year_of_era.wrapping_div(4))
            .saturating_sub(year_of_era.wrapping_div(100)),
    );
    let shifted_month = day_of_year
        .saturating_mul(5)
        .saturating_add(2)
        .wrapping_div(153);
    let day = day_of_year
        .saturating_sub(
            shifted_month
                .saturating_mul(153)
                .saturating_add(2)
                .wrapping_div(5),
        )
        .saturating_add(1);
    let month = if shifted_month < 10 {
        shifted_month.saturating_add(3)
    } else {
        shifted_month.saturating_sub(9)
    };
    let year = year_of_era
        .saturating_add(era.saturating_mul(400))
        .saturating_add(if month <= 2 { 1 } else { 0 });
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_count_is_its_calendar_date() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(civil(20_796), (2026, 12, 9));
    }
}
