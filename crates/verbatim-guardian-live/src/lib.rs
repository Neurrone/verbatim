//! Every item of Windows' surroundings the guardian names, each by name, so that
//! its door to Windows is this one list (the tier check's `DOORS`). It is a crate
//! of its own because `verbatim-live`, the readers' and Core's shell's door, holds
//! the readers' code, which the guardian must not.
//!
//! [`before`] is apart: it runs before the guardian has a recorder, so none of it
//! writes a line, and nothing else is to name it.
//!
//! Tier: Windows-specific, in no role. Only the guardian may depend on it. It has no
//! code of its own, so no thread and no state; what an item does, and on which thread,
//! is said where it is defined.

#![forbid(unsafe_code)]

/// What a launch does before it is the guardian and has a recorder: its own label and
/// clock, its options, the running Verbatim it asks to exit or ends, the message box
/// of one that fails, and its log's folder. Its text log alone tells of it.
pub mod before {
    pub use verbatim_process::clock::hand_on;
    pub use verbatim_process::guardian::job::{Child, children};
    pub use verbatim_process::guardian::pipe::{
        Client, Created, InstanceWait, Opened, Reply, create, instance_name, open, wait_free,
    };
    pub use verbatim_process::guardian::window::show_message;
    pub use verbatim_process::session::{Station, current as current_session};
    pub use verbatim_process::start_fault;
    pub use verbatim_process::{make_launch_logs, write_errors_to};
    pub use verbatim_win32::integrity::ProcessLabel;
}

/// The processes the guardian starts, watches and ends, and its own end.
pub mod process {
    pub use verbatim_process::ExitRead;
    pub use verbatim_process::child::end_without_detach;
    pub use verbatim_process::error_reporting::keep_away;
    pub use verbatim_process::guardian::job::{
        Access, GenerationJob, InJob, JobList, ProcessHandle, system_time,
    };
}

/// The guardian's end of the instance pipe, which launches connect to.
pub mod instance {
    pub use verbatim_process::guardian::pipe::{Begun, Finished, InstancePipe, Pending};
}

/// The guardian's side of its link to a Core.
pub mod core {
    pub use verbatim_process::arguments::GENERATION;
    pub use verbatim_process::crash::Answered;
    pub use verbatim_process::guardian::page::CoreLink;
    pub use verbatim_process::guardian::requests::{Asked, Request};
}

/// The guardian's window, its one wait, the clock it judges by and the screen reader
/// flag.
pub mod window {
    pub use verbatim_process::guardian::window::{
        GuardianWindow, SessionMessage, Waitable, Woken, on_console_close, set_screen_reader_flag,
        unbiased_now,
    };
}

/// Core's dumps: what one holds, where it goes and the one thread that writes each.
pub mod dump {
    pub use verbatim_process::crash::{
        CrashRecord, DumpWriter, Minidump, Snapshot, Stacks, WriterEnd,
    };
    pub use verbatim_process::recording::dump::{Destination, Dump, Kind, Named, ToCopy};
    pub use verbatim_process::recording::trace::{
        RingOf, SectionValue, Traced, dumps_argument, section as ring_section,
    };
    pub use verbatim_win32::section::Section;
}

/// The guardian's own recorder, the recording process and what a Core is told of both.
pub mod recording {
    pub use verbatim_process::recording::args::{
        CoreRecording, GenerationRecording, Record, Recorded, RecordingLevel,
    };
    pub use verbatim_process::recording::copier::Copier;
    pub use verbatim_process::recording::folder::{OfLog, folders};
    pub use verbatim_process::recording::link::RecorderLink;
    pub use verbatim_process::recording::start::{Build, Starting, start_over};
    pub use verbatim_process::signal::Signal;
}

/// What places a time of the guardian's in a line.
pub mod clock {
    pub use verbatim_process::clock::{frequency, offset};
}

/// The process's log, and the proof of a thread that may block.
pub mod run {
    pub use verbatim_process::log::{
        Chosen, FOLDER_VARIABLE, LogFolder, ProcessName, ended, finish, start, write_panics,
    };
    pub use verbatim_process::report_error;
    pub use verbatim_win32::threads::MayBlock;
}
