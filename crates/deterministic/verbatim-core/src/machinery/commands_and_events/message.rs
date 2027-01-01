//! What Core's shell has said ([`Input::Say`](crate::machinery::reducer::Input::Say)), or
//! Core itself between focuses, a synthesizer not started: the job that says it, queued behind what waits, as NVDA's `ui.message`
//! called from a queued function speaks in its turn.

use verbatim_model::SegmentContent;

use super::speech::Span;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::queue::{Entry, Running};
use crate::machinery::reducer::started::About;

/// The job of one message.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Job(pub(in crate::machinery) SegmentContent);

impl From<Job> for crate::features::Job {
    fn from(job: Job) -> Self {
        Self::Message(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        "message"
    }

    fn about(&self) -> About {
        About::NOTHING
    }

    fn run(self, mut cx: Cx) -> Running {
        Box::pin(async move {
            cx.say([Span::of(self.0)]);
            Ok(())
        })
    }
}
