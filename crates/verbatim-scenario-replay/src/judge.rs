//! What a replay finds that differs from its recording
//! (`books/dev/src/explanation/design/recording.md`, "Matching a call to its answer"): misses, which fail the
//! scenario, and departures from the recorded order or content, which are
//! listed.

use std::fmt::Display;

use verbatim_recording::ids::LogId;

/// The misses and departures found so far, each one greppable line.
#[derive(Debug, Default)]
pub struct Judge {
    /// Each call the recording does not answer, key decided otherwise, or
    /// callback with no registration: each fails the scenario.
    pub misses: Vec<String>,
    /// Each hand-off, clock read or call taken otherwise than recorded.
    pub departures: Vec<String>,
}

impl Judge {
    /// Lists a miss of process `of`.
    pub fn miss(&mut self, of: &LogId, what: impl Display) {
        self.misses.push(format!("miss {of}: {what}"));
    }

    /// Lists a departure of process `of`.
    pub fn departure(&mut self, of: &LogId, what: impl Display) {
        self.departures.push(format!("departure {of}: {what}"));
    }
}
