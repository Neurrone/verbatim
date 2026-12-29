//! Every item of Windows' surroundings Core's shell names, each by name,
//! so that its door to Windows is this one list (the tier
//! check's `DOORS`). None is a recorded call, each for its reason below: a read whose answer
//! Core decides on, such as a reader's exit code, is a recorded call of
//! `ProcessApi` instead, and is not here.
//!
//! - its link's ports, pipes and inboxes, and its launches, waits and
//!   exits: what they read reaches Core's thread as stamped hand-off lines,
//!   a failure to join the port or to start an exit's wait among them,
//!   which Core's thread posts to itself, and what Core writes, launches or
//!   ends is the reducer's effects, which the replay steps again, so a call
//!   line would write a fact twice (Claude, 2026-12-11);
//! - its guardian's page: Core only writes to it, the busy stamp each turn
//!   and the exiting signal once, and reads nothing back, so the page holds
//!   no input the replay reads;
//! - its dumps: the dump thread copies sections and writes files, and
//!   answers the control plane with the dump's folder; Core's thread
//!   decides nothing on them, so they hold no input the replay reads;
//! - its log, its clock's hand-on and its threads' priorities: outputs and
//!   the process's own set-up, never answers; each clock read the reducer
//!   takes is a `clock` line through `ClockApi`.
//!
//! The items taken by a crate that `DOORS` names beside this door (Core's
//! port and the hook's post to it, speech's queue, the control plane's completions)
//! are listed here too, since Core's shell hands them on.

/// What held work asks Windows, on a short-lived thread, whose answer reaches Core's
/// thread as a stamped hand-off line.
pub mod held {
    pub use verbatim_win32::clipboard;
}

/// Core's ports, its I/O thread's reads and its writes to its children.
pub mod link {
    pub use verbatim_process::link::{
        Arrived, Decode, PipeWriter, ReadControl, ReadSet, RootPort, SleepTimer, Slept, Unsent,
        Woke, decode, encode, framed,
    };
    pub use verbatim_process::overlapped::Completion;
    pub use verbatim_process::overlapped::Wakes;
    pub use verbatim_process::port_queue::{PortQueue, Poster, Received, Unposted, port_queue};
    pub use verbatim_process::transport::{PortReader, Reading};
}

/// The launch of a reader: its pipes, its line and its job.
pub mod launch {
    pub use verbatim_process::arguments::rewrite::{ListenerLine, OutpostLine};
    pub use verbatim_process::arguments::{GENERATION, OutpostOptions, Pipes};
    pub use verbatim_process::crash::CrashLink;
    pub use verbatim_process::overlapped::{End, Flow, pipe};
    pub use verbatim_process::recording::args::{
        CoreRecording, GenerationRecording, Recorded, Recording, Refused, set_once,
    };
    pub use verbatim_process::recording::start::{Build, Own, Starting};
    pub use verbatim_process::recording::trace::{self, DUMPS, InheritedSection, SectionValue};
    pub use verbatim_process::transport::EVENT_PIPE_BUFFER;
    pub use verbatim_process::{ChildEnds, ChildSpec, EndRefused, Kept, ReaderGiven, launch_kept};
}

/// A synthesizer host's launch, its process and its pipes' frames.
pub mod hosts {
    pub use verbatim_process::transport::{Took, put_frame};
    pub use verbatim_process::{
        ChildEnds, ChildSpec, Contained, ExitRead, launch_with_ends as launch,
    };
}

/// Core's shell's dumps (`books/dev/src/explanation/design/dumps.md`, "Dumps"):
/// what a dump holds, where it goes and the one thread that writes each.
pub mod dump {
    pub use verbatim_process::crash::{
        Asked, Coming, CrashWatch, DumpWriter, Minidump, Stacks, WriterEnd,
    };
    pub use verbatim_process::recording::copier::Copier;
    pub use verbatim_process::recording::dump::{Destination, Dump, Kind, Named, ToCopy};
    pub use verbatim_process::recording::trace::Traced;
    pub use verbatim_win32::section::View;
}

/// Core's end of the pipe it asks its guardian for a recording on.
pub mod recording {
    pub use verbatim_process::guardian::requests::CoreEnd;
}

/// A process's end and the waits on it, Core's own integrity level and
/// Windows' build, each read once at its start and carried in its recorded start facts, and the
/// parse of a test's start fault.
pub mod process {
    pub use verbatim_process::child::end_without_detach;
    pub use verbatim_process::run::{ProcessRead, read_process, run_state, this_process};
    pub use verbatim_process::start_fault;
    pub use verbatim_win32::integrity::own_integrity;
    pub use verbatim_win32::machine::windows_build;
    pub use verbatim_win32::process::{ExitWait, Exiting};
    pub use verbatim_windows_calls::ended::RunState;
}

/// Core's side of its guardian's page, its crash handshake, and whether
/// Windows Error Reporting handles its crashes.
pub mod guardian {
    pub use verbatim_process::crash::{
        CRASH, CrashReason, handshake, install_exception_filter, park_forever, take as take_crash,
    };
    pub use verbatim_process::error_reporting;
    pub use verbatim_process::guardian::page::{
        ExitingSignal, GuardianLink, LinkMiss, StampReader, StampWriter, Started, Stops,
    };
}

/// The process's one panic hook and its one catch.
pub mod panics {
    pub use verbatim_process::panics::{Panicked, Policy, catching, install};
}

/// The process's log, its clock and its threads' priorities.
///
/// Core's shell reads no time to step its reducer at, since a turn gives its
/// own. It is given what is left until a due, and a type no reducer takes for
/// what it tells the control plane and the audio recorder, and for a speech
/// callback's time that cannot be placed.
pub mod run {
    pub use verbatim_process::clock::{
        ToldAt, Unplaced, at_us, counter, frequency, hand_on, left_until,
    };
    pub use verbatim_process::log::{
        Chosen, FOLDER_VARIABLE, LogFolder, ProcessName, ended, finish, on_error, start,
    };
    pub use verbatim_process::report_error;
    pub use verbatim_process::scheduling::{ThreadPriority, own_priority, prioritize_role};
}
