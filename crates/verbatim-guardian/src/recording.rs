//! The guardian's part of a run recording: the folder's take, its own log, the recording
//! process's start, and what it reads of that process at each Core
//! generation's start.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use verbatim_log::{self as log, Category};
use verbatim_process::ExitRead;
use verbatim_process::guardian::job::ProcessHandle;
use verbatim_process::recording::args::{GenerationRecording, Level, Record, Recorded};
use verbatim_process::recording::link::RecorderLink;
use verbatim_process::recording::segments::SegmentNames;
use verbatim_process::recording::start::{Build, Starting, start_over};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Apartment, ExitLine, Got};
use verbatim_recording::recorder::{self, Carrier, GuardianLines as _, Recorder, carrier};
use verbatim_win32::segment::{self, NewSegment};

/// The recording process's executable, beside the guardian's.
const RECORDER: &str = "verbatim-recorder.exe";

/// How long the guardian waits for the recording process's `ready` before
/// Core's first generation: the token's creation with its margin at
/// `detailed`, and the first frame's 30 s with 5 s of margin at `video`.
pub fn ready_limit(level: Level) -> std::time::Duration {
    match level {
        Level::Detailed => std::time::Duration::from_secs(5),
        Level::Video => std::time::Duration::from_secs(35),
    }
}

/// What the guardian records with, for its whole run.
#[derive(Debug)]
pub enum GuardianRecording {
    /// No recording: no flag, or a folder not taken.
    Off,
    /// It records into `folder` at `level`.
    On {
        /// The folder, taken.
        folder: PathBuf,
        /// The level.
        level: Level,
        /// The recording process.
        recorder: RecorderProcess,
        /// The guardian's own recorder, as its start handed it.
        log: &'static Recorder,
    },
}

/// The recording process, as the guardian last learnt it.
#[derive(Debug)]
pub enum RecorderProcess {
    /// It was started: its handle, read when a decision needs it.
    Started {
        /// Its process.
        process: ProcessHandle,
        /// Its process id.
        pid: NonZeroU32,
        /// Its events.
        link: RecorderLink,
    },
    /// It has exited, and its exit is written.
    Exited,
    /// It could not be started.
    NotStarted,
}

/// Takes `record`'s folder, makes its blob store, and starts the guardian's
/// recorder and the recording process; a folder that cannot be taken, or
/// whose store cannot be made, leaves recording off, logged, with its
/// first segment deleted.
pub fn start(record: Record, own_folder: &Path) -> GuardianRecording {
    let Record::On { level, folder } = record else {
        return GuardianRecording::Off;
    };
    let first = match take(&folder) {
        Ok(first) => first,
        Err(why) => {
            log::warning!(
                Category::Recording,
                folder = %folder.display(), why, "the recording's folder was not taken; Verbatim runs unrecorded"
            );
            return GuardianRecording::Off;
        }
    };
    // The blob store's one creator, before any process that stores starts.
    let store = folder.join(verbatim_recording::load::BLOBS);
    if let Err(error) = std::fs::create_dir(&store) {
        log::warning!(
            Category::Recording,
            store = %store.display(), %error, "the recording's blob store was not made; Verbatim runs unrecorded"
        );
        if let Err(error) = first.delete() {
            log::warning!(
                Category::Recording,
                %error, "the recording's first segment could not be deleted"
            );
        }
        return GuardianRecording::Off;
    }
    let log = start_over(
        first,
        SegmentNames {
            folder: folder.clone(),
            id: LogId::Guardian,
        },
        Build {
            commit: env!("VERBATIM_COMMIT"),
            profile: Build::profile(),
        },
        Starting {
            role: "guardian launch",
            apartment: Apartment::None,
            // No replay runs the guardian.
            start: verbatim_recording::start::Start::Unreplayed,
        },
    );
    let exe = own_folder.join(RECORDER);
    let started = RecorderLink::new().and_then(|link| {
        let (process, pid) = link.start(&exe, &folder, level)?;
        Ok((link, process, pid))
    });
    let recorder = match started {
        Ok((link, process, pid)) => {
            if let Some(pid) = NonZeroU32::new(pid) {
                log::info!(
                    Category::Recording,
                    pid,
                    ?level,
                    "the recording process started"
                );
                RecorderProcess::Started { process, pid, link }
            } else {
                log::defect!(Category::Recording, "the recording process's id reads as 0");
                RecorderProcess::NotStarted
            }
        }
        Err(error) => {
            log::warning!(
                Category::Recording,
                %error, exe = %exe.display(), "the recording process could not start; each process records its log alone"
            );
            RecorderProcess::NotStarted
        }
    };
    GuardianRecording::On {
        folder,
        level,
        recorder,
        log,
    }
}

/// Takes `folder`: creates it, or finds it existing, then creates
/// `guardian-1.jsonl` in it new, and checks that the folder holds nothing
/// else, deleting the file if it does.
fn take(folder: &Path) -> Result<NewSegment, String> {
    match std::fs::create_dir(folder) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(format!("it could not be made: {error}")),
    }
    let path = folder.join(format!("{}-1.jsonl", LogId::Guardian));
    let first = segment::create_new(&path)
        .map_err(|error| format!("{} could not be created new: {error}", path.display()))?;
    // An entry that cannot be read is taken as something else.
    let alone = std::fs::read_dir(folder).and_then(|entries| {
        for entry in entries {
            if entry?.path() != path {
                return Ok(false);
            }
        }
        Ok(true)
    });
    let why = match alone {
        Ok(true) => return Ok(first),
        Ok(false) => "it holds something else".to_owned(),
        Err(error) => format!("it could not be read: {error}"),
    };
    match first.delete() {
        Ok(()) => Err(why),
        Err(error) => Err(format!(
            "{why}; {} could not be deleted: {error}",
            path.display()
        )),
    }
}

impl GuardianRecording {
    /// The guardian's recorder: the one its start handed out, or the
    /// recorder of what does not record when it is off.
    pub fn log(&self) -> &'static Recorder {
        match self {
            Self::On { log, .. } => log,
            Self::Off => recorder::unrecorded(),
        }
    }

    /// What writes the guardian's own lines.
    pub fn lines(&self) -> Carrier<carrier::Guardian> {
        Carrier::of(self.log())
    }

    /// The run's recording's folder; none when it does not record.
    pub fn folder(&self) -> Option<&Path> {
        match self {
            Self::On { folder, .. } => Some(folder),
            Self::Off => None,
        }
    }

    /// Whether it waits for the recording process before Core's first
    /// generation, and how long.
    pub fn awaits(&self) -> Option<std::time::Duration> {
        match self {
            Self::On {
                level,
                recorder: RecorderProcess::Started { .. },
                ..
            } => Some(ready_limit(*level)),
            Self::On { .. } | Self::Off => None,
        }
    }

    /// The recording process's handle and `ready`, for the wait before
    /// Core's first generation.
    pub fn awaited(&self) -> Option<(&ProcessHandle, &verbatim_process::signal::Signal)> {
        match self {
            Self::On {
                recorder: RecorderProcess::Started { process, link, .. },
                ..
            } => Some((process, &link.ready)),
            Self::On { .. } | Self::Off => None,
        }
    }

    /// Whether the Core about to start records, and what it says, read
    /// now: the recording process's handle, `ready` and, at `video`,
    /// `video_running`. An exit read for the first time is written.
    pub fn for_next_core(&mut self) -> GenerationRecording {
        self.read_exit();
        let Self::On {
            folder,
            level,
            recorder,
            ..
        } = self
        else {
            return GenerationRecording::DoesNotRecord;
        };
        let recorded = match recorder {
            RecorderProcess::Started { link, .. } if link.ready.is_set() => match level {
                Level::Detailed => Recorded::Detailed,
                Level::Video if link.video_running.is_set() => Recorded::Video,
                Level::Video => Recorded::VideoFailed,
            },
            RecorderProcess::Started { .. }
            | RecorderProcess::Exited
            | RecorderProcess::NotStarted => Recorded::RecorderFailed,
        };
        GenerationRecording::Records {
            folder: folder.clone(),
            recorded,
        }
    }

    /// Writes the recording process's exit, the first time its handle is
    /// read signalled.
    pub fn read_exit(&mut self) {
        let Self::On { recorder, log, .. } = self else {
            return;
        };
        let RecorderProcess::Started { process, pid, .. } = recorder else {
            return;
        };
        match process.exit() {
            ExitRead::Running => {}
            ExitRead::Exited(code) => {
                log::warning!(
                    Category::Recording,
                    pid = *pid,
                    code,
                    "the recording process has exited"
                );
                write_exit(Carrier::of(log), *pid, process, code);
                *recorder = RecorderProcess::Exited;
            }
            ExitRead::Unread(error) => {
                log::warning!(
                    Category::Recording,
                    pid = *pid, %error, "the recording process has exited; its code is unread"
                );
                *recorder = RecorderProcess::Exited;
            }
            // Not known to have exited: judged again at the next read.
            ExitRead::WaitFailed(error) => {
                log::warning!(
                    Category::Recording,
                    pid = *pid, %error, "whether the recording process has exited is unread"
                );
            }
        }
    }
}

/// Writes a process's exit code to the guardian's log, keyed by its id
/// and creation time, read only while the guardian records; a creation
/// time that cannot be read is written as such.
pub fn write_exit(
    lines: Carrier<carrier::Guardian>,
    pid: NonZeroU32,
    process: &ProcessHandle,
    code: u32,
) {
    lines.exit(|| ExitLine {
        pid,
        created: Got::of(&process.created()),
        code: Got::Read(code),
    });
}
