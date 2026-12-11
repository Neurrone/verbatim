//! A process's start, the one door that hands out its recorder
//! (`docs/design/recording.md`, "Choosing recording at start"): the
//! recorder is started and installed once, before any thread but its log's
//! writer and its segment thread, and given to `Recorded` and the shells'
//! neutral halves, so that no writer reads a process-wide recorder.

use std::path::Path;

use verbatim_process::recording::start::{Build, Starting};
use verbatim_recording::ids::LogId;
use verbatim_recording::recorder::{self, Recorder};

use crate::Live;

/// Whether a process records, as its command line says.
#[derive(Clone, Copy, Debug)]
pub enum Recording<'a> {
    /// It records into `folder`, its log named `id`.
    On {
        /// The recording's folder.
        folder: &'a Path,
        /// The process's log.
        id: LogId,
    },
    /// It does not record.
    Off,
}

impl Live {
    /// Starts the process's recorder as `recording` says, `Recorder::Off`
    /// when it does not record or its recorder cannot start, and hands it
    /// out. Called once, on the process's main thread, before any other
    /// thread but its log's writer.
    #[must_use]
    pub fn start(recording: Recording<'_>, build: Build, starting: Starting) -> &'static Recorder {
        match recording {
            Recording::On { folder, id } => {
                verbatim_process::recording::start::start(folder, id, build, starting)
            }
            Recording::Off => match recorder::install(Recorder::off()) {
                Ok(recorder) => recorder,
                Err((first, _refused)) => {
                    tracing::error!(
                        target: verbatim_model::DEFECT_TARGET,
                        "a second recorder was started in one process"
                    );
                    first
                }
            },
        }
    }
}
