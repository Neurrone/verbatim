//! What joins the guardian to the recording process:
//! the recording process's
//! internal command line, `--folder <path> --level <level> --handles
//! <guardian>,<ready>,<video_running>,<stop>`, with the four handles it
//! inherits, made by the guardian ([`RecorderLink`]) and taken once by the
//! recording process ([`RecorderStart`]). No pipe joins them, and no
//! message of Core's protocol.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt;
use std::os::windows::io::AsRawHandle as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{INFINITE, WaitForMultipleObjects};

use crate::job::{ProcessHandle, launch_outside_jobs};
use verbatim_process_record::recording::args::RecordingLevel;
use verbatim_recording::recorder::Recorder;
use verbatim_win32::command_line::quote;
use verbatim_win32::signal::Signal;

/// The recording process's flag of its folder.
const FOLDER: &str = "--folder";
/// Its flag of the level.
const LEVEL: &str = "--level";
/// Its flag of the handles it inherits.
const HANDLES: &str = "--handles";
/// The finalize command's flag.
pub const FINALIZE: &str = "--finalize";

/// The guardian's side: the recording process's events, and its own
/// process handle, which the recording process inherits.
#[derive(Debug)]
pub struct RecorderLink {
    /// The guardian's own process, to be waited on.
    guardian: ProcessHandle,
    /// Set by the recording process once it holds its token, and its video
    /// runs or failed; manual-reset, never consumed by a
    /// read.
    pub ready: Signal,
    /// Set by the recording process while its video runs; manual-reset.
    pub video_running: Signal,
    /// Set by the guardian to end the recording while Verbatim runs on, once
    /// every log's rest is saved; manual-reset.
    pub stop: Signal,
}

impl RecorderLink {
    /// New events, and this process's handle.
    ///
    /// # Errors
    ///
    /// An event or the handle could not be made.
    pub fn new() -> std::io::Result<Self> {
        Ok(Self {
            guardian: ProcessHandle::own()?,
            ready: Signal::new()?,
            video_running: Signal::new()?,
            stop: Signal::new()?,
        })
    }

    /// Starts the recording process `exe` over `folder` at `level`, in no
    /// job of its own, inheriting the four handles and this process's
    /// standard handles: its handle and process id. The launch, and the
    /// process's end where the guardian ends it, are written by `recorder`.
    ///
    /// # Errors
    ///
    /// The process could not be created.
    pub fn start(
        &self,
        exe: &Path,
        folder: &Path,
        level: RecordingLevel,
        recorder: &'static Recorder,
    ) -> std::io::Result<(ProcessHandle, u32)> {
        let inherited = [
            self.guardian.handle().owned(),
            self.ready.handle(),
            self.video_running.handle(),
            self.stop.handle(),
        ];
        let values: Vec<String> = inherited
            .iter()
            .map(|handle| handle.as_raw_handle().expose_provenance().to_string())
            .collect();
        let mut line = OsString::from(FOLDER);
        line.push(" ");
        line.push(quote(folder.as_os_str()));
        line.push(format!(
            " {LEVEL} {} {HANDLES} {}",
            level.name(),
            values.join(",")
        ));
        launch_outside_jobs(exe, &line, &inherited, recorder)
    }
}

/// What the recording process starts with, parsed once.
#[derive(Debug)]
pub struct RecorderStart {
    /// The recording's folder.
    pub folder: PathBuf,
    /// Its level.
    pub level: RecordingLevel,
    /// The guardian's process, opened to be waited on.
    pub guardian: ProcessHandle,
    /// Set once the token is held and the video runs or failed.
    pub ready: Signal,
    /// Set while the video runs.
    pub video_running: Signal,
    /// Set to end the recording while the guardian runs on.
    pub stop: Signal,
}

/// How a recording ended, as its recording process is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingEnd {
    /// It was stopped, and Verbatim runs on.
    Stopped,
    /// The guardian ended.
    GuardianEnded,
}

/// Waits up to `within` for the recording's end: `stop` set, or the exit of
/// `guardian`. None where neither has come.
///
/// # Errors
///
/// The wait's error.
pub fn wait_end(
    stop: &Signal,
    guardian: &ProcessHandle,
    within: Duration,
) -> std::io::Result<Option<RecordingEnd>> {
    let handles = [
        verbatim_win32::values::raw(stop.handle()),
        verbatim_win32::values::raw(guardian.handle().owned()),
    ];
    let limit = u32::try_from(within.as_millis()).unwrap_or(INFINITE);
    // SAFETY: handles both borrowed values own, open across the wait.
    let woken = unsafe { WaitForMultipleObjects(&handles, false, limit) };
    // Of two that are signalled the first is given.
    match woken.0.checked_sub(WAIT_OBJECT_0.0) {
        Some(0) => Ok(Some(RecordingEnd::Stopped)),
        Some(1) => Ok(Some(RecordingEnd::GuardianEnded)),
        _ if woken == WAIT_TIMEOUT => Ok(None),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// What the recording process was asked to do.
#[derive(Debug)]
pub enum RecorderCommand {
    /// Record a run under its guardian.
    Record(RecorderStart),
    /// `--finalize <folder>`: finalize a folder left unfinalized.
    Finalize(PathBuf),
}

/// Why the recording process's command line was refused.
#[derive(Debug)]
pub struct RecorderRefused(pub String);

impl fmt::Display for RecorderRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl RecorderCommand {
    /// Parses `args`, the command line after the program's name, as
    /// `args_os` gives it, taking the handles it names.
    ///
    /// # Safety
    ///
    /// Called once, before any thread starts: the handles named are those
    /// this process inherited for the link, owned by nothing else.
    ///
    /// # Errors
    ///
    /// The line is neither form, or a handle is not open.
    pub unsafe fn parse(args: &[OsString]) -> Result<Self, RecorderRefused> {
        let refused = |why: &str| RecorderRefused(why.to_owned());
        match args {
            [flag, folder] if flag == FINALIZE => {
                let folder = std::path::absolute(folder).map_err(|error| {
                    RecorderRefused(format!("{FINALIZE} {}: {error}", folder.display()))
                })?;
                Ok(Self::Finalize(folder))
            }
            [
                folder_flag,
                folder,
                level_flag,
                level,
                handles_flag,
                handles,
            ] if folder_flag == FOLDER && level_flag == LEVEL && handles_flag == HANDLES => {
                let level =
                    RecordingLevel::parse(level).ok_or_else(|| refused("an unknown level"))?;
                let values: Vec<usize> = handles
                    .to_str()
                    .ok_or_else(|| refused("handles that are not Unicode"))?
                    .split(',')
                    .map(str::parse)
                    .collect::<Result<_, _>>()
                    .map_err(|error| {
                        RecorderRefused(format!("handles that are not numbers: {error}"))
                    })?;
                let [guardian, ready, video_running, stop] = values[..] else {
                    return Err(refused("not four handles"));
                };
                if BTreeSet::from([guardian, ready, video_running, stop]).len() != 4 {
                    return Err(refused("a handle named twice"));
                }
                let open = |error: std::io::Error| {
                    RecorderRefused(format!("a handle is not open: {error}"))
                };
                // SAFETY: the caller's promise; each value is distinct.
                let guardian = unsafe { ProcessHandle::inherited(guardian) }.map_err(open)?;
                // SAFETY: as above.
                let ready = unsafe { Signal::inherited(ready) }.map_err(open)?;
                // SAFETY: as above.
                let video_running = unsafe { Signal::inherited(video_running) }.map_err(open)?;
                // SAFETY: as above.
                let stop = unsafe { Signal::inherited(stop) }.map_err(open)?;
                Ok(Self::Record(RecorderStart {
                    folder: PathBuf::from(folder),
                    level,
                    guardian,
                    ready,
                    video_running,
                    stop,
                }))
            }
            _ => Err(refused(
                "it is started by Verbatim's guardian, or as --finalize <folder>",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stop ends the recording while its guardian runs on; until then a bounded
    /// wait finds no end.
    #[test]
    fn a_stop_ends_a_recording_whose_guardian_runs() {
        let link = RecorderLink::new().unwrap();
        let ended = |within| wait_end(&link.stop, &link.guardian, within).unwrap();
        assert_eq!(ended(Duration::from_millis(1)), None);
        link.stop.set().unwrap();
        assert_eq!(ended(Duration::MAX), Some(RecordingEnd::Stopped));
    }

    /// The finalize command's folder is made absolute; anything else that
    /// is not the guardian's line is refused.
    #[test]
    fn the_finalize_command_and_a_stranger_line() {
        // SAFETY: no handle is named.
        let parsed = unsafe { RecorderCommand::parse(&[FINALIZE.into(), "rel".into()]) };
        let Ok(RecorderCommand::Finalize(folder)) = parsed else {
            panic!("{parsed:?}");
        };
        assert!(folder.is_absolute());
        for line in [
            vec![],
            vec![OsString::from("--folder")],
            vec![FINALIZE.into()],
        ] {
            // SAFETY: no handle is named.
            assert!(unsafe { RecorderCommand::parse(&line) }.is_err());
        }
    }
}
