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
use verbatim_process::arguments::rewrite::{Inherited, LineRefused, ListenerLine, OutpostLine};
use verbatim_process::recording::args::Recording;
use verbatim_process::recording::start::{Build, Starting};
use verbatim_process::recording::trace::{InheritedSection, Traced};
use verbatim_recording::ids::LogId;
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

    /// Starts the recorder of the log `line` names as `recording`, which
    /// its parse gave, says, into segments or its ring, its `process` line
    /// holding `starting`'s `Start`, `Recorder::Off` when it neither
    /// records nor traces or its recorder cannot start, and hands it out.
    /// Called once, on the process's main thread, before any other thread
    /// but its log's writer.
    #[must_use]
    pub fn start(
        line: &impl Logged,
        recording: Recording<InheritedSection>,
        build: Build,
        starting: Starting,
    ) -> &'static Recorder {
        Self::start_keeping(line, recording, build, starting).0
    }

    /// Starts the recorder as [`Self::start`] does, and hands out its own
    /// section too when its ring began there, for a process that dumps
    /// its own section: Core.
    #[must_use]
    pub fn start_keeping(
        line: &impl Logged,
        recording: Recording<InheritedSection>,
        build: Build,
        starting: Starting,
    ) -> (&'static Recorder, Option<Traced>) {
        let Some(pid) = NonZeroU32::new(std::process::id()) else {
            log::defect!(
                Category::Recording,
                "this process's id reads as 0; it runs unrecorded"
            );
            return (off(), None);
        };
        verbatim_process::recording::start::start_keeping(
            recording,
            line.log_id(pid),
            build,
            starting,
        )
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
    use std::path::PathBuf;

    use verbatim_process::arguments::rewrite::{Inherited, ListenerLine, OutpostLine};
    use verbatim_process::recording::args::Recording;
    use verbatim_recording::ids::{LogId, ReaderRole};

    use super::Line;

    fn line(text: &str) -> Vec<OsString> {
        text.split(' ').map(OsString::from).collect()
    }

    const RECORDING: &str = "--pipe-in 412 --pipe-out 416 --generation 2.5 --recording-folder runs";

    /// A reader's line that records names its folder, and its log by the
    /// reader's own role, Core's generation and the launch's peer
    /// generation.
    #[test]
    fn a_readers_recording_line_names_its_log_by_its_role() {
        let pid = NonZeroU32::new(7).unwrap();
        let generation = NonZeroU32::new(2).unwrap();
        let peer = NonZeroU64::new(5).unwrap();
        let (outpost_inherited, outpost) =
            <(Inherited, OutpostLine)>::parse(line(RECORDING)).unwrap();
        let (listener_inherited, listener) =
            <(Inherited, ListenerLine)>::parse(line(RECORDING)).unwrap();
        for (inherited, id, role) in [
            (outpost_inherited, outpost.log_id(pid), ReaderRole::Outpost),
            (
                listener_inherited,
                listener.log_id(pid),
                ReaderRole::Listener,
            ),
        ] {
            assert_eq!(
                inherited.recording,
                Recording::Recorded {
                    folder: PathBuf::from("runs")
                }
            );
            assert_eq!(
                id,
                LogId::Reader {
                    role,
                    pid,
                    generation,
                    peer
                }
            );
        }
    }

    /// A line with no recording is off, and a traced one names its
    /// section.
    #[test]
    fn a_line_with_no_recording_has_no_log() {
        let (parsed, _) = <(Inherited, OutpostLine)>::parse(line(
            "--pipe-in 412 --pipe-out 416 --generation 2.5",
        ))
        .unwrap();
        assert_eq!(parsed.recording, Recording::Off);
        let (traced, _) = <(Inherited, ListenerLine)>::parse(line(
            "--pipe-in 412 --pipe-out 416 --generation 2.5 --trace 420",
        ))
        .unwrap();
        let Recording::Traced { section } = traced.recording else {
            panic!("traced");
        };
        assert_eq!(section.value(), 420);
    }
}
