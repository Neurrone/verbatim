//! The files a launched child's standard output and error go to.

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, IntoRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};

use verbatim_log::{Category, VERBATIM_LOG};
use verbatim_model::Pid;
use verbatim_win32::run::{ProcessRead, read_process};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
use windows::Win32::System::Console::{STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};

use crate::log::{self, ProcessName};

/// How many Verbatim launches keep their log directories: this one and the
/// newest earlier ones, and any older one still running beside them.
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
/// last created in each). Whatever else is in `logs`, a file or a folder
/// whose name is not a pid as a launch writes it, is no launch's and stays.
/// An older launch that is still running keeps its directory whole, from before it opens a file there: the directory's name
/// is its pid, so whether it runs is asked of Windows, and a later launch
/// removes the directory once it has ended.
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
        let Some(pid) = launch_of(&path) else {
            continue;
        };
        if path.is_dir() && path != own {
            let modified = entry.metadata().and_then(|metadata| metadata.modified());
            launches.push((modified.ok(), pid, path));
        }
    }
    launches.sort_by_key(|launch| std::cmp::Reverse(launch.0));
    for (_, pid, path) in launches.into_iter().skip(KEPT_LAUNCH_LOGS - 1) {
        if launch_ended(pid) {
            let _ = fs::remove_dir_all(path);
        }
    }
    Ok(own)
}

/// The launch whose log directory `path` is, by the pid it is named for;
/// `None` for a name that is not a pid as [`launch_log_dir`] writes it, such
/// as `008`.
fn launch_of(path: &Path) -> Option<Pid> {
    let name = path.file_name()?.to_str()?;
    let pid = Pid::known(name.parse().ok()?)?;
    (pid.to_string() == name).then_some(pid)
}

/// Whether the launch `pid` has ended: no process has the pid. One that
/// cannot be read may still run. A pid Windows has given to another process
/// since keeps the launch's directory until that one ends.
fn launch_ended(pid: Pid) -> bool {
    read_process(pid) == ProcessRead::Ended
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
    unsafe { SetStdHandle(STD_ERROR_HANDLE, HANDLE(file.as_raw_handle())) }
        .map_err(std::io::Error::other)?;
    let _ = file.into_raw_handle();
    Ok(())
}

/// Leaves this process with no standard output, so that what is printed from
/// now on goes nowhere at once: Rust's standard output asks for its handle
/// at each print, and takes the error of a missing one as written
/// (`library/std/src/io/stdio.rs`, `handle_ebadf`, and
/// `library/std/src/sys/stdio/windows.rs`, `get_handle`, at 1.101.0). The
/// handle itself stays open.
///
/// # Errors
///
/// The call's error.
pub(crate) fn take_standard_output_away() -> std::io::Result<()> {
    // SAFETY: changes this process's own table of standard handles alone.
    unsafe { SetStdHandle(STD_OUTPUT_HANDLE, HANDLE::default()) }.map_err(std::io::Error::other)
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
#[must_use]
pub fn child_log_handle(exe_path: &Path, name: &ProcessName) -> Option<OwnedHandle> {
    let dir = log::launch_folder(exe_path.parent()?)?;
    if let Err(error) = std::fs::create_dir_all(&dir) {
        verbatim_log::warning!(
            Category::General,
            %error, "could not create the child logs directory"
        );
        return None;
    }
    match append_to(&dir.join(format!("{}.log", name.as_str()))) {
        Ok(file) => Some(file.into()),
        Err(error) => {
            verbatim_log::warning!(Category::General, %error, "could not open a child log file");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::OpenOptionsExt;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, SystemTime};

    use verbatim_test_temp::TempFolder;
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES};

    use super::*;

    /// Makes launch `pid`'s folder in `logs`, holding `files`, last changed
    /// `minutes` ago.
    fn launch(logs: &Path, pid: u32, files: &[&str], minutes: u64) -> PathBuf {
        folder(logs, &pid.to_string(), files, minutes)
    }

    /// Makes the folder `name` in `logs` as [`launch`] does.
    fn folder(logs: &Path, name: &str, files: &[&str], minutes: u64) -> PathBuf {
        let folder = logs.join(name);
        fs::create_dir_all(&folder).unwrap();
        for file in files {
            fs::write(folder.join(file), "a line").unwrap();
        }
        let changed = SystemTime::now() - Duration::from_secs(minutes * 60);
        fs::OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(&folder)
            .unwrap()
            .set_modified(changed)
            .unwrap();
        folder
    }

    /// Windows' `sort`, which runs until its input is closed: it stands for
    /// a launch's guardian.
    fn guardian() -> Child {
        Command::new("sort.exe")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    }

    /// The folders of running launches, one just made with no file open in
    /// it and one whose child ended and left its log, outlive any number of
    /// newer launches; once their launches end, the next launch removes
    /// them, and of the ended ones the newest stay.
    #[test]
    fn a_running_launch_keeps_its_folder_past_the_newest_ten() {
        let parent = TempFolder::new("launch-logs");
        let logs = parent.join("logs");
        let mut guardians = [guardian(), guardian()];
        let starting = launch(&logs, guardians[0].id(), &[], 60);
        let running = launch(&logs, guardians[1].id(), &["listener.log"], 50);
        // Ids past any Windows gives, so that no process has them.
        let ended: Vec<PathBuf> = (0..12)
            .map(|n| {
                launch(
                    &logs,
                    4_000_000_000 + n * 4,
                    &["listener.log"],
                    u64::from(n),
                )
            })
            .collect();
        let own = make_launch_logs(&parent).unwrap();
        let kept = |folder: &PathBuf| folder.exists();
        assert!(kept(&own));
        assert!(kept(&starting), "a launch that has opened no file");
        assert!(kept(&running.join("listener.log")), "an ended child's log");
        assert!(ended[..9].iter().all(kept));
        assert!(!ended[9..].iter().any(kept));

        for guardian in &mut guardians {
            drop(guardian.stdin.take());
            guardian.wait().unwrap();
        }
        make_launch_logs(&parent).unwrap();
        assert!(!kept(&starting) && !kept(&running));
        assert!(ended[..9].iter().all(kept));
    }

    /// What is no launch's stays however many launches are newer, and takes
    /// the place of none: a folder whose name is no pid, or one written as no
    /// launch writes it, and a log copied into `logs` itself.
    #[test]
    fn what_no_launch_made_stays() {
        let parent = TempFolder::new("launch-logs-others");
        let logs = parent.join("logs");
        let by_hand = [
            ("kept by hand", 0),
            ("0", 90),
            ("008", 90),
            ("+8", 90),
            ("0012348", 90),
        ]
        .map(|(name, minutes)| folder(&logs, name, &["verbatim.log"], minutes));
        let copied = logs.join("verbatim.log");
        fs::write(&copied, "a line").unwrap();
        let ended: Vec<PathBuf> = (0..10)
            .map(|n| launch(&logs, 4_000_000_000 + n * 4, &[], 1 + u64::from(n)))
            .collect();
        make_launch_logs(&parent).unwrap();
        assert!(copied.exists());
        for folder in by_hand {
            assert!(folder.join("verbatim.log").exists(), "{folder:?}");
        }
        assert!(ended[..9].iter().all(|folder| folder.exists()));
        assert!(!ended[9].exists());
    }
}
