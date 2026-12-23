//! What Core's shell has said ([`Input::Say`](super::reducer::Input::Say)), or
//! Core itself between focuses, a synthesizer not started: the job that says it, queued behind what waits, as NVDA's `ui.message`
//! called from a queued function speaks in its turn.

use verbatim_model::SegmentContent;
use verbatim_protocol::peer::EventKind;

use super::cx::Cx;
use super::queue::{Entry, Running};
use super::speech::Span;
use super::started::StartedPlace;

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

    fn about(&self) -> (Option<EventKind>, StartedPlace) {
        (None, StartedPlace::Nowhere)
    }

    fn run(self, mut cx: Cx) -> Running {
        Box::pin(async move {
            cx.say([Span::new(self.0)]);
            Ok(())
        })
    }
}
