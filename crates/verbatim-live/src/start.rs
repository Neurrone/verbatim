//! A process's start, the one door that reads its command line and hands
//! out its recorder (`docs/design/recording.md`, "Choosing recording at
//! start"): the line is parsed once, by [`Live::arguments`], and the
//! recorder is started and installed once, by [`Live::start`], before any
//! thread but its log's writer and its segment thread, its `process` line
//! holding the process's `Start`, then given to the shells' neutral halves,
//! so that no writer reads a process-wide recorder. Its input lines'
//! capability is moved into the one [`InputWriter`] the recorded platform and
//! every other `Recorded` API is made with, and nowhere else.

use std::ffi::OsString;
use std::num::NonZeroU32;
use std::path::Path;

use verbatim_process::InheritedPipes;
use verbatim_process::arguments::rewrite::{LineRefused, ListenerLine, OutpostLine};
use verbatim_process::recording::args::ChildRecording;
use verbatim_process::recording::start::{Build, Starting};
use verbatim_protocol::api::InputWriter;
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::recorder::{self, InputLines, Recorder};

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
    /// The folder and the log it records into, as the process `pid`;
    /// none when it does not record.
    fn log(&self, pid: NonZeroU32) -> Option<(&Path, LogId)>;
}

/// The log of a reader of `role` that `recording` says records.
fn reader_log(
    recording: &ChildRecording,
    role: ReaderRole,
    pid: NonZeroU32,
) -> Option<(&Path, LogId)> {
    match recording {
        ChildRecording::On {
            folder,
            generation,
            peer,
        } => Some((
            folder,
            LogId::Reader {
                role,
                pid,
                generation: *generation,
                peer: *peer,
            },
        )),
        ChildRecording::Off => None,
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
    fn log(&self, pid: NonZeroU32) -> Option<(&Path, LogId)> {
        reader_log(&self.recording, ReaderRole::Outpost, pid)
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
    fn log(&self, pid: NonZeroU32) -> Option<(&Path, LogId)> {
        reader_log(&self.recording, ReaderRole::Listener, pid)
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

    /// Starts the process's recorder as `line` says, its `process` line
    /// holding `starting`'s `Start`, `Recorder::Off` when it does not
    /// record or its recorder cannot start, and hands it out with the
    /// writer of its input lines. Called once, on the process's main
    /// thread, before any other thread but its log's writer.
    #[must_use]
    pub fn start(line: &impl Logged, build: Build, starting: Starting) -> Recording {
        let (recorder, lines) = Self::recorder(line, build, starting);
        Recording {
            recorder,
            writer: Box::leak(Box::new(InputWriter::new(lines))),
        }
    }

    /// The recorder as `line` says, with its input lines' capability.
    fn recorder(
        line: &impl Logged,
        build: Build,
        starting: Starting,
    ) -> (&'static Recorder, InputLines) {
        let Some(pid) = NonZeroU32::new(std::process::id()) else {
            tracing::error!(target: verbatim_model::DEFECT_TARGET,
                "this process's id reads as 0; it runs unrecorded");
            return off();
        };
        match line.log(pid) {
            Some((folder, id)) => {
                verbatim_process::recording::start::start(folder, id, build, starting)
            }
            None => off(),
        }
    }
}

/// A started process's recorder, and the one writer of its input lines,
/// which every `Recorded` API of the process is made with.
#[derive(Clone, Copy, Debug)]
pub struct Recording {
    /// The recorder, for the shells' neutral halves.
    pub recorder: &'static Recorder,
    /// The writer of its input lines.
    pub writer: &'static InputWriter,
}

/// Installs and hands out the recorder of a process that does not record.
fn off() -> (&'static Recorder, InputLines) {
    let recorder = match recorder::install(Recorder::off()) {
        Ok(recorder) => recorder,
        Err((first, _refused)) => {
            tracing::error!(
                target: verbatim_model::DEFECT_TARGET,
                "a second recorder was started in one process"
            );
            first
        }
    };
    (recorder, InputLines::off())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::num::{NonZeroU32, NonZeroU64};
    use std::path::Path;

    use verbatim_process::InheritedPipes;
    use verbatim_process::arguments::rewrite::{ListenerLine, OutpostLine};
    use verbatim_recording::ids::{LogId, ReaderRole};

    use super::{Line, Logged};

    fn line(text: &str) -> Vec<OsString> {
        text.split(' ').map(OsString::from).collect()
    }

    const RECORDING: &str = "--pipe-in 412 --pipe-out 416 --recording-folder runs \
                             --recording-generation 2 --recording-peer 5";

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
            (outpost.log(pid), ReaderRole::Outpost),
            (listener.log(pid), ReaderRole::Listener),
        ] {
            assert_eq!(
                parsed,
                Some((
                    Path::new("runs"),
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

    /// A line with no recording has no log.
    #[test]
    fn a_line_with_no_recording_has_no_log() {
        let pid = NonZeroU32::new(7).unwrap();
        let (_, parsed) =
            <(InheritedPipes, OutpostLine)>::parse(line("--pipe-in 412 --pipe-out 416")).unwrap();
        assert_eq!(parsed.log(pid), None);
    }
}
