//! The announcement at Core's start while the run is recorded
//! (`docs/design/recording.md`, section 7.6): the level Core was handed,
//! said in its first turn, after the start sound and before the focus.
//! NVDA has no such message; the difference is Dickson's ruling.

use verbatim_model::Message;

use crate::machinery::cx::Cx;
use crate::machinery::failure::GaveUp;
use crate::machinery::queue::{Entry, Running};
use crate::machinery::speech::Span;

/// The job that says the recording's level.
#[derive(Debug)]
pub struct Job {
    /// What is said.
    said: Message,
}

impl Job {
    /// The job that says `said`.
    #[must_use]
    pub fn new(said: Message) -> Self {
        Self { said }
    }
}

impl From<Job> for super::Job {
    fn from(job: Job) -> Self {
        Self::Recording(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        "recording announcement"
    }

    fn run(self, mut cx: Cx) -> Running {
        Box::pin(async move {
            cx.say([Span::message(self.said)]);
            Ok::<(), GaveUp>(())
        })
    }
}
