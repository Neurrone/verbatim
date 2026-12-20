//! A process's start, the one door that reads its command line and hands
//! out its recorder: the line is parsed once, by [`Live::arguments`], and the
//! recorder is started and installed once, by [`Live::start`], before any
//! thread but its log's writer and its segment thread, into the segments
//! of a recorded run or the ring of a traced one, its `process` line
//! holding the process's `Start`, then given to `Recorded` and the shells'
//! neutral halves, so that no writer reads a process-wide recorder.

use std::ffi::OsString;
use std::num::NonZeroU32;

use verbatim_log::{self as log, Category};
use verbatim_model::ReaderGeneration;
use verbatim_process::InheritedPipes;
use verbatim_process::arguments::rewrite::{LineRefused, ListenerLine, OutpostLine};
use verbatim_process::recording::args::ChildRecording;
use verbatim_process::recording::start::{Build, Recording, Starting};
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::recorder::{self, Recorder};

use crate::Live;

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

/// What a process's line says of its recording.
pub trait Logged {
    /// Where its lines go, and the log they are, as the process `pid`.
    fn recording(&self, pid: NonZeroU32) -> Recording<'_>;
}

/// Where the lines of a reader of `role` go, as `recording` says.
fn reader_recording(
    recording: &ChildRecording,
    role: ReaderRole,
    generation: ReaderGeneration,
    pid: NonZeroU32,
) -> Recording<'_> {
    let id = LogId::Reader {
        role,
        pid,
        generation: generation.core,
        peer: generation.peer,
    };
    match recording {
        ChildRecording::On { folder } => Recording::Recorded { folder, id },
        ChildRecording::Traced { section } => Recording::Traced {
            section: *section,
            id,
        },
        ChildRecording::Off => Recording::Off,
    }
}

/// An outpost's line, with the pipes it inherited.
impl Line for (InheritedPipes, OutpostLine) {
    type Refused = LineRefused;

    fn parse(arguments: Vec<OsString>) -> Result<Self, LineRefused> {
        OutpostLine::parse(arguments)
    }
}

impl Logged for OutpostLine {
    fn recording(&self, pid: NonZeroU32) -> Recording<'_> {
        reader_recording(&self.recording, ReaderRole::Outpost, self.generation, pid)
    }
}

/// The listener's line, with the pipes it inherited.
impl Line for (InheritedPipes, ListenerLine) {
    type Refused = LineRefused;

    fn parse(arguments: Vec<OsString>) -> Result<Self, LineRefused> {
        ListenerLine::parse(arguments)
    }
}

impl Logged for ListenerLine {
    fn recording(&self, pid: NonZeroU32) -> Recording<'_> {
        reader_recording(&self.recording, ReaderRole::Listener, self.generation, pid)
    }
}

impl Live {
    /// The process's command line, read and parsed once, first thing in
    /// its `main`.
    ///
    /// # Errors
    ///
    /// The line is malformed.
    pub fn arguments<L: Line>() -> Result<L, L::Refused> {
        L::parse(std::env::args_os().skip(1).collect())
    }

    /// Starts the process's recorder as `line` says, into segments or its
    /// ring, its `process` line holding `starting`'s `Start`,
    /// `Recorder::Off` when it neither records nor traces or its recorder
    /// cannot start, and hands it out. Called once, on the process's main
    /// thread, before any other thread but its log's writer.
    #[must_use]
    pub fn start(line: &impl Logged, build: Build, starting: Starting) -> &'static Recorder {
        let Some(pid) = NonZeroU32::new(std::process::id()) else {
            log::defect!(
                Category::Recording,
                "this process's id reads as 0; it runs unrecorded"
            );
            return off();
        };
        verbatim_process::recording::start::start(line.recording(pid), build, starting)
    }
}

/// Installs and hands out the recorder of a process that does not record.
fn off() -> &'static Recorder {
    match recorder::install(Recorder::off()) {
        Ok(recorder) => recorder,
        Err((first, _refused)) => {
            log::defect!(
                Category::Recording,
                "a second recorder was started in one process"
            );
            first
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::num::{NonZeroU32, NonZeroU64};
    use std::path::Path;

    use verbatim_process::InheritedPipes;
    use verbatim_process::arguments::rewrite::{ListenerLine, OutpostLine};
    use verbatim_process::recording::start::Recording;
    use verbatim_recording::ids::{LogId, ReaderRole};

    use super::{Line, Logged};

    /// The folder and log a recording names, or the section and log a
    /// trace names; neither when off.
    fn named(recording: Recording<'_>) -> Option<(Result<&Path, usize>, LogId)> {
        match recording {
            Recording::Recorded { folder, id } => Some((Ok(folder), id)),
            Recording::Traced { section, id } => Some((Err(section), id)),
            Recording::Off => None,
        }
    }

    fn line(text: &str) -> Vec<OsString> {
        text.split(' ').map(OsString::from).collect()
    }

    const RECORDING: &str = "--pipe-in 412 --pipe-out 416 --generation 2.5 --recording-folder runs";

    /// A reader's line that records names its log by the reader's own role,
    /// Core's generation and the launch's peer generation.
    #[test]
    fn a_readers_recording_line_names_its_log_by_its_role() {
        let pid = NonZeroU32::new(7).unwrap();
        let generation = NonZeroU32::new(2).unwrap();
        let peer = NonZeroU64::new(5).unwrap();
        let (_, outpost) = <(InheritedPipes, OutpostLine)>::parse(line(RECORDING)).unwrap();
        let (_, listener) = <(InheritedPipes, ListenerLine)>::parse(line(RECORDING)).unwrap();
        for (parsed, role) in [
            (named(outpost.recording(pid)), ReaderRole::Outpost),
            (named(listener.recording(pid)), ReaderRole::Listener),
        ] {
            assert_eq!(
                parsed,
                Some((
                    Ok(Path::new("runs")),
                    LogId::Reader {
                        role,
                        pid,
                        generation,
                        peer
                    }
                ))
            );
        }
    }

    /// A line with no recording has no log, and a traced one names its
    /// section with the log.
    #[test]
    fn a_line_with_no_recording_has_no_log() {
        let pid = NonZeroU32::new(7).unwrap();
        let (_, parsed) = <(InheritedPipes, OutpostLine)>::parse(line(
            "--pipe-in 412 --pipe-out 416 --generation 2.5",
        ))
        .unwrap();
        assert_eq!(named(parsed.recording(pid)), None);
        let (_, traced) = <(InheritedPipes, ListenerLine)>::parse(line(
            "--pipe-in 412 --pipe-out 416 --generation 2.5 --trace 420",
        ))
        .unwrap();
        let Some((Err(420), LogId::Reader { role, .. })) = named(traced.recording(pid)) else {
            panic!("traced into section 420");
        };
        assert_eq!(role, ReaderRole::Listener);
    }
}
