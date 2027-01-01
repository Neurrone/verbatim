//! The door to Windows of Core's shell and of speech's: every item of `verbatim-win32`,
//! `verbatim-pipes`, `verbatim-process` and `verbatim-process-record` they name, each by
//! name, so that the door is this one file (the tier check's `DOORS`), in two lists:
//! [`speech`] is all that `verbatim-speech-shell` may name, and the rest is Core's shell's,
//! which `cargo xtask ci`'s check of sealed records holds each to. Core's shell's acts on
//! its own process, its harness and the keyboard ([`acts`]), and the disk its settings are
//! written to ([`settings_disk`]), are made here too.
//!
//! What something outside Verbatim decides is a recorded call
//! (`verbatim_windows_calls::api`): an item here that makes one, such as a launch, the
//! dump thread or the clipboard, takes the recorder that writes it. The rest, which takes
//! none, is no call or needs no line:
//!
//! - its link's ports, pipes and inboxes, and its waits: what they bring reaches Core's
//!   thread as stamped hand-off lines, a failure to join the port or to start an exit's
//!   wait among them, and what Core writes is a hand-off too, so a call line would write
//!   a fact twice (Claude, 2026-12-11);
//! - how a synthesizer's host ended, which the `host_ended` line holds;
//! - its guardian's page, which is Verbatim's own memory;
//! - its log, its panic hook, exception filter and error mode, its clock's hand-on, its
//!   threads' priorities and its own end: the process's own set-up. Each clock read the
//!   reducer takes is a `clock` line through `ClockApi`;
//! - the files of a recording and of a dump's rings, since a line about a line has no end;
//! - what it reads of itself and of Windows as it starts, before it has a recorder, which
//!   its `process` line holds.
//!
//! The items taken by a crate that `DOORS` names beside this door (Core's
//! port and the hook's post to it, the control plane's completions)
//! are listed here too, since Core's shell hands them on.
//!
//! It is a crate of its own, though a small one, because the tier check works by crate:
//! without it Core's shell would depend on the four crates whole, and could make any of
//! their calls with no line.
//!
//! Tier: Windows-specific, in no role. Only Core's shell, speech's and the API matrix may depend on it. It has no
//! thread of its own but the one a test's fault panics on; what an item does, and on which thread, is said where it is
//! defined.

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_used
    )
)]
#![forbid(unsafe_code)]

mod disk;
mod shell;
mod strokes;

pub use disk::settings_disk;
pub use shell::{Acts, acts};

/// What Core reads before it has a recorder, which nothing after its start is to name.
pub mod before {
    pub use verbatim_process::links::start::file_read;
}

/// The process's command line, parsed once, and its recorder, started once.
pub mod start {
    pub use verbatim_process::links::start::{Line, Logged, arguments, start};
}

/// Windows' reads of windows and processes and the run's clock, each call with its line.
pub mod system {
    pub use verbatim_win32::system::{SystemCalls, SystemTurns, system, system_turns};
}

/// What held work asks Windows, on a short-lived thread, whose answer reaches Core's
/// thread as a stamped hand-off line.
pub mod held {
    pub use verbatim_win32::clipboard;
}

/// All that `verbatim-speech-shell` may name of this door, and none else: its port, its
/// hosts' launch, processes and pipes, its clock, its turns and its threads.
pub mod speech {
    pub use verbatim_pipes::link::{PipeWriter, Unsent};
    pub use verbatim_pipes::overlapped::{Completion, End, Flow, pipe};
    pub use verbatim_pipes::port_queue::{PortQueue, Poster, Received, port_queue};
    pub use verbatim_pipes::transport::{PortReader, Reading, Took, put_frame};
    pub use verbatim_process::{ChildEnds, ChildSpec, Contained, ExitRead, launch_host};
    pub use verbatim_process_record::log::ProcessName;
    pub use verbatim_win32::clock::{ToldAt, at_us};
    pub use verbatim_win32::process::{ExitWait, Exiting};
    pub use verbatim_win32::scheduling::{ThreadPriority, prioritize_role, render_audio};
    pub use verbatim_win32::short_lived;
    pub use verbatim_win32::system::{SystemTurns, system_turns};
}

/// Core's ports, its I/O thread's reads and its writes to its children.
pub mod link {
    pub use verbatim_pipes::link::{
        PipeWriter, RootPort, SleepTimer, Slept, Undecoded, Unsent, Woke, decode, framed,
    };
    pub use verbatim_pipes::overlapped::Completion;
    pub use verbatim_pipes::overlapped::Wakes;
    pub use verbatim_pipes::port_queue::{PortQueue, Poster, Received, Unposted, port_queue};
    pub use verbatim_pipes::transport::{Parts, PortReader, Reading};
}

/// The launch of a reader: its pipes, its line and its job.
pub mod launch {
    pub use verbatim_pipes::overlapped::{End, Flow, pipe};
    pub use verbatim_pipes::transport::EVENT_PIPE_BUFFER;
    pub use verbatim_process::links::arguments::rewrite::{ListenerLine, OutpostLine};
    pub use verbatim_process::links::arguments::{GENERATION, OutpostOptions, Pipes};
    pub use verbatim_process::{
        ChildEnds, ChildSpec, EndRefused, Kept, ReaderGiven, launch_reader,
    };
    pub use verbatim_process_record::crash::CrashLink;
    pub use verbatim_process_record::recording::args::{
        CoreRecording, GenerationRecording, Recorded, Recording, Refused, set_once,
    };
    pub use verbatim_process_record::recording::start::{Build, Own, Starting};
    pub use verbatim_process_record::recording::trace::{
        self, DUMPS, InheritedSection, SectionValue,
    };
}

/// Core's shell's dumps (`books/dev/src/explanation/design/dumps.md`, "Dumps"):
/// what a dump holds, where it goes and the one thread that writes each.
pub mod dump {
    pub use verbatim_process::watch::CrashWatch;
    pub use verbatim_process_record::crash::{
        Asked, Coming, DumpWriter, Minidump, Stacks, WriterEnd,
    };
    pub use verbatim_process_record::recording::copier::Copier;
    pub use verbatim_process_record::recording::dump::{Destination, Dump, Kind, Named, ToCopy};
    pub use verbatim_process_record::recording::trace::Traced;
    pub use verbatim_win32::section::View;
}

/// Core's end of the pipe it asks its guardian for a recording on.
pub mod recording {
    pub use verbatim_process::links::requests::CoreEnd;
}

/// A process's end and the waits on it, Core's own integrity level and
/// Windows' build, each read once at its start and carried in its recorded start facts, and the
/// parse of a test's start fault.
pub mod process {
    pub use verbatim_process::links::run::own_run;
    pub use verbatim_process::links::start_fault;
    pub use verbatim_win32::ending::end_without_detach;
    pub use verbatim_win32::integrity::own_integrity;
    pub use verbatim_win32::machine::windows_build;
    pub use verbatim_win32::process::{ExitWait, Exiting};
    pub use verbatim_win32::run::this_process;
}

/// Core's side of its guardian's page, its crash handshake, and whether
/// Windows Error Reporting handles its crashes.
pub mod guardian {
    pub use verbatim_process::links::page::{
        ExitingSignal, GuardianLink, StampReader, StampWriter, Started, Stops,
    };
    pub use verbatim_process_record::crash::{
        CRASH, CrashReason, handshake, install_exception_filter, park_forever, take as take_crash,
    };
    pub use verbatim_win32::error_reporting;
    pub use verbatim_win32::inheriting::LinkMiss;
}

/// The process's one panic hook and its one catch.
pub mod panics {
    pub use verbatim_process_record::panics::{Policy, install};
    pub use verbatim_win32::catching::{Panicked, catching};
}

/// The process's log, its clock and its threads' priorities.
///
/// Core's shell reads no time to step its reducer at, since a turn gives its
/// own. It is given what is left until a due, and a type no reducer takes for
/// what it tells the control plane and the audio recorder, and for a speech
/// callback's time that cannot be placed.
pub mod run {
    pub use verbatim_process_record::log::{
        Chosen, FOLDER_VARIABLE, LogFolder, ProcessName, ended, finish, on_error, start,
    };
    pub use verbatim_win32::clock::{
        ToldAt, Unplaced, at_us, counter, frequency, hand_on, left_until,
    };
    pub use verbatim_win32::scheduling::{ThreadPriority, own_priority, prioritize_role};
    pub use verbatim_win32::short_lived;
}
