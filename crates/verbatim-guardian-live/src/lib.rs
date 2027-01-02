//! Where the guardian's calls to Windows are made, recorded and named: its door to
//! Windows (the tier check's `DOORS`), which passes on what the guardian needs alone.
//!
//! - What the guardian alone asks of Windows is made here, behind safe types, each call
//!   whose answer something outside Verbatim decides written through `Recorded`: the
//!   instance pipe (`pipe.rs`), the guardian's window, its one wait, the clock it judges
//!   by and the screen reader flag (`guardian_window.rs`), and a recording's folder
//!   (`folder.rs`).
//! - What other programs of Verbatim ask too is made in the crates below, and named
//!   here. What the guardian shares with a Core, its page and its requests' pipe among
//!   it, is `verbatim_process::links`', since Core holds the other end.
//!
//! [`before`] is apart: it runs before the guardian has a recorder, so none of it
//! writes a line, and nothing else is to name it.
//!
//! Tier: Windows-specific, in no role. Only the guardian may depend on it, and the
//! end-to-end agent, which asks which Verbatim runs. It starts no thread. Its state is the window's: what its procedure was told, for the thread that
//! made the window, and what the console's close runs. Start reading at this file.

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
// A wrapper crate: it wraps a Windows or C interface behind a safe API, so
// its unsafe code is allowed here and denied in every crate that uses it.
#![allow(unsafe_code)]

mod folder;
mod guardian_window;
mod pipe;

/// What a launch does before it is the guardian and has a recorder: its own label and
/// clock, its options, the running Verbatim it asks to exit or ends, the message box
/// of one that fails, and its log's folder. Its text log alone tells of it.
pub mod before {
    pub use crate::guardian_window::show_message;
    pub use crate::pipe::{
        Client, Created, InstanceWait, Opened, Reply, create, instance_name, open, same_file,
        wait_free,
    };
    pub use verbatim_process::job::{Child, children};
    pub use verbatim_process::links::start_fault;
    pub use verbatim_process_record::launch_logs::{make_launch_logs, write_errors_to};
    pub use verbatim_win32::clock::hand_on;
    pub use verbatim_win32::integrity::ProcessLabel;
    pub use verbatim_win32::session::{Station, current as current_session};
}

/// The processes the guardian starts, watches and ends, and its own end.
pub mod process {
    pub use verbatim_process::ExitRead;
    pub use verbatim_process::job::{
        Access, GenerationJob, InJob, JobList, ProcessHandle, system_time,
    };
    pub use verbatim_win32::ending::end_without_detach;
    pub use verbatim_win32::error_reporting::keep_away;
}

/// The guardian's end of the instance pipe, which launches connect to.
pub mod instance {
    pub use crate::pipe::{Begun, Finished, InstancePipe, Pending};
}

/// The guardian's side of its link to a Core.
pub mod core {
    pub use verbatim_process::links::arguments::GENERATION;
    pub use verbatim_process::links::page::CoreLink;
    pub use verbatim_process::links::requests::{Asked, Request};
    pub use verbatim_process_record::crash::Answered;
}

/// The guardian's window, its one wait, the clock it judges by and the screen reader
/// flag.
pub mod window {
    pub use crate::guardian_window::{
        GuardianWindow, SessionMessage, Waitable, Woken, on_console_close, set_screen_reader_flag,
        unbiased_now,
    };
}

/// Core's dumps: what one holds, where it goes and the one thread that writes each.
pub mod dump {
    pub use verbatim_process_record::crash::{
        CrashRecord, DumpWriter, Minidump, Snapshot, Stacks, WriterEnd,
    };
    pub use verbatim_process_record::recording::dump::{Destination, Dump, Kind, Named, ToCopy};
    pub use verbatim_process_record::recording::trace::{
        RingOf, SectionValue, Traced, dumps_argument, section as ring_section,
    };
    pub use verbatim_win32::section::Section;
}

/// The guardian's own recorder, the recording process and what a Core is told of both.
pub mod recording {
    pub use crate::folder::{OfLog, folders};
    pub use verbatim_process::links::recorder::RecorderLink;
    pub use verbatim_process_record::recording::args::{
        CoreRecording, GenerationRecording, Record, Recorded, RecordingLevel,
    };
    pub use verbatim_process_record::recording::copier::Copier;
    pub use verbatim_process_record::recording::start::{Build, Starting, start_over};
    pub use verbatim_win32::signal::Signal;
}

/// What places a time of the guardian's in a line.
pub mod clock {
    pub use verbatim_win32::clock::{frequency, offset};
}

/// The process's log, and the proof of a thread that may block.
pub mod run {
    pub use verbatim_process_record::log::{
        Chosen, FOLDER_VARIABLE, LogFolder, ProcessName, ended, finish, start, write_panics,
    };
    pub use verbatim_win32::threads::MayBlock;
}
