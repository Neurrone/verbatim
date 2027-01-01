//! A process's start, the one door that reads its command line and hands
//! out its recorder: the line is parsed once, by [`arguments`], and the
//! recorder is started and installed once, by [`start`], before any
//! thread but its log's writer, into the ring in the section it inherited,
//! which a recorded run's copier copies, its `process` line
//! holding the process's `Start`, then given to `Recorded` and the shells'
//! neutral halves, so that no writer reads a process-wide recorder.

use std::ffi::OsString;
use std::num::NonZeroU32;
use std::path::Path;

use verbatim_log::{self as log, Category};
use verbatim_recording::ids::LogId;
use verbatim_recording::recorder::Recorder;
use verbatim_recording::start::FileRead;

use crate::links::arguments::rewrite::{Inherited, LineRefused, ListenerLine, OutpostLine};
use verbatim_process_record::recording::args::Recording;
use verbatim_process_record::recording::start::{Build, Own, Starting};
use verbatim_process_record::recording::trace::InheritedSection;

/// A process's command line, parsed once at its start.
pub trait Line: Sized {
    /// Why a line is refused.
    type Refused;

    /// Parses `arguments`, the process's arguments after its own name.
    ///
    /// # Errors
    ///
    /// The line is malformed.
    fn parse(arguments: Vec<OsString>) -> Result<Self, Self::Refused>;
}

/// What a process's line says of its log.
pub trait Logged {
    /// The log it writes, as the process `pid`.
    fn log_id(&self, pid: NonZeroU32) -> LogId;
}

/// An outpost's line, with what it inherited.
impl Line for (Inherited, OutpostLine) {
    type Refused = LineRefused;

    fn parse(arguments: Vec<OsString>) -> Result<Self, LineRefused> {
        OutpostLine::parse(arguments)
    }
}

impl Logged for OutpostLine {
    fn log_id(&self, pid: NonZeroU32) -> LogId {
        self.log_id(pid)
    }
}

/// The listener's line, with what it inherited.
impl Line for (Inherited, ListenerLine) {
    type Refused = LineRefused;

    fn parse(arguments: Vec<OsString>) -> Result<Self, LineRefused> {
        ListenerLine::parse(arguments)
    }
}

impl Logged for ListenerLine {
    fn log_id(&self, pid: NonZeroU32) -> LogId {
        self.log_id(pid)
    }
}

/// The process's command line, read and parsed once, first thing in
/// its `main`.
///
/// # Errors
///
/// The line is malformed.
pub fn arguments<L: Line>() -> Result<L, L::Refused> {
    L::parse(std::env::args_os().skip(1).collect())
}

/// Starts the recorder of the log `line` names as `recording`, which
/// its parse gave, says, its `process` line
/// holding `starting`'s `Start`, one that writes nothing when it neither
/// records nor traces or its recorder cannot start, and hands it out,
/// with what the process keeps of its own ring.
/// Called once, on the process's main thread, before any other thread
/// but its log's writer.
#[must_use]
pub fn start(
    line: &impl Logged,
    recording: Recording<InheritedSection>,
    build: Build,
    starting: Starting,
) -> (&'static Recorder, Option<Own>) {
    let Some(pid) = NonZeroU32::new(std::process::id()) else {
        log::defect!(
            Category::Recording,
            "this process's id reads as 0; it runs unrecorded"
        );
        return (
            verbatim_process_record::recording::start::install_off(),
            None,
        );
    };
    verbatim_process_record::recording::start::start(recording, line.log_id(pid), build, starting)
}

/// The file at `path`, read whole before the process has a recorder, whose `process`
/// line holds what this gives: no line is written of this read.
#[must_use]
pub fn file_read(path: &Path) -> FileRead<Vec<u8>> {
    FileRead::of(std::fs::read(path))
}
