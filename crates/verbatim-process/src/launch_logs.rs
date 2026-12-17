//! The files a launched child's standard output and error go to.

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, IntoRawHandle};
use std::path::{Path, PathBuf};

use verbatim_log::{Category, VERBATIM_LOG};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
use windows::Win32::System::Console::{STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};

use crate::inherited::to_io;
use crate::log::{self, ProcessName};

/// How many Verbatim launches keep their log directories: this one and the
/// newest earlier ones.
const KEPT_LAUNCH_LOGS: usize = 10;

/// The directory this Verbatim launch's child logs go to:
/// `logs\<Verbatim's pid>` next to the executables in `exe_dir`. One
/// directory per launch, so the end-to-end harness collects exactly one
/// launch's logs and a reused application pid never appends to an older
/// application's log. A later Verbatim that reuses this pid finds no writer
/// left in the directory, because every child sits in a kill-on-close job
/// and dies with the Verbatim that started it.
#[must_use]
pub fn launch_log_dir(exe_dir: &Path) -> PathBuf {
    exe_dir.join("logs").join(std::process::id().to_string())
}

/// Makes this launch's log directory, [`launch_log_dir`]: empties it if an
/// earlier process with the same pid left one, and removes all but the
/// newest [`KEPT_LAUNCH_LOGS`] launch directories (by the time a file was
/// last created in each), along with any log the earlier layout left
/// directly in `logs`. Removal is partial for a launch that is still
/// running: the log files its processes hold open stay, and a later launch
/// removes them.
///
/// # Errors
///
/// The error of a directory that could not be created; a failed removal
/// is passed over.
pub fn make_launch_logs(exe_dir: &Path) -> std::io::Result<PathBuf> {
    let own = launch_log_dir(exe_dir);
    let _ = fs::remove_dir_all(&own);
    fs::create_dir_all(&own)?;
    let Ok(entries) = fs::read_dir(exe_dir.join("logs")) else {
        return Ok(own);
    };
    let mut launches = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path != own {
                let modified = entry.metadata().and_then(|metadata| metadata.modified());
                launches.push((modified.ok(), path));
            }
        } else if path.extension().is_some_and(|extension| extension == "log") {
            let _ = fs::remove_file(&path);
        }
    }
    launches.sort_by_key(|launch| std::cmp::Reverse(launch.0));
    for (_, path) in launches.into_iter().skip(KEPT_LAUNCH_LOGS - 1) {
        let _ = fs::remove_dir_all(path);
    }
    Ok(own)
}

/// Makes [`VERBATIM_LOG`] in `folder`, the launch's, this process's standard
/// error for the rest of its life, so that every line it writes, its panic
/// line among them, goes there, and so does every line of a child it passes
/// its standard error on to. The standard error it was given stays open and
/// is written no more.
///
/// # Errors
///
/// The error of a file that could not be opened or made standard error; the
/// one the process was given then stays.
pub fn write_errors_to(folder: &Path) -> std::io::Result<()> {
    let file = append_to(&folder.join(VERBATIM_LOG))?;
    // SAFETY: a file handle just opened, given up below, so it stays open
    // for the process's life.
    unsafe { SetStdHandle(STD_ERROR_HANDLE, HANDLE(file.as_raw_handle())) }.map_err(to_io)?;
    let _ = file.into_raw_handle();
    Ok(())
}

/// Leaves this process with no standard output, so that what is printed from
/// now on goes nowhere at once: Rust's standard output asks for its handle
/// at each print, and takes the error of a missing one as written
/// (`library/std/src/io/stdio.rs`, `handle_ebadf`, and
/// `library/std/src/sys/stdio/windows.rs`, `get_handle`, at 1.100.1). The
/// handle itself stays open.
///
/// # Errors
///
/// The call's error.
pub(crate) fn take_standard_output_away() -> std::io::Result<()> {
    // SAFETY: changes this process's own table of standard handles alone.
    unsafe { SetStdHandle(STD_OUTPUT_HANDLE, HANDLE::default()) }.map_err(to_io)
}

/// Opens the log file at `path`, created if needed, for appending alone:
/// Windows writes each call's bytes at the file's end in one step, so the
/// lines of several processes in one file never split each other. Anyone
/// may read it meanwhile, or write it, and no one may delete it.
fn append_to(path: &Path) -> std::io::Result<fs::File> {
    fs::OpenOptions::new()
        .append(true)
        .create(true)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
        .open(path)
}

/// Opens (creating if needed) the log file a spawned child's output is
/// redirected into, returning an append-mode handle, not yet inheritable,
/// or `None`
/// if the logs directory or file could not be created, since logging is
/// diagnostics and must never fail a spawn. `name` names the file
/// inside this launch's log folder ([`log::launch_folder`]): the one the
/// guardian made, none when it could not, and for a process with no
/// guardian [`launch_log_dir`], where the end-to-end harness reads it.
/// Append mode so a crashed child's log and its replacement's both survive
/// in one file.
pub(super) fn child_log_handle(exe_path: &Path, name: &ProcessName) -> Option<HANDLE> {
    let dir = log::launch_folder(exe_path.parent()?)?;
    if let Err(error) = std::fs::create_dir_all(&dir) {
        verbatim_log::warning!(
            Category::General,
            %error, "could not create the child logs directory"
        );
        return None;
    }
    match append_to(&dir.join(format!("{}.log", name.as_str()))) {
        Ok(file) => Some(HANDLE(file.into_raw_handle())),
        Err(error) => {
            verbatim_log::warning!(Category::General, %error, "could not open a child log file");
            None
        }
    }
}
