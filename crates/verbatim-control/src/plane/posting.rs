//! What Core posts to the plane: each answer, each broadcast, and what it
//! keeps of speech.

use verbatim_log::{self as log, Category};
use verbatim_model::{TraceId, UtteranceEnding, UtteranceId};
use verbatim_process::clock::ToldAt;
use verbatim_process::link::{Inbox, Unposted};
use verbatim_protocol::peer::end::ChildEnd;
use verbatim_protocol::peer::{ProcessRun, Time};

use super::CoreStatus;
use crate::protocol::{Frame, JobPlace, LatencyRecord, ReplyPayload};

/// Core's answer to a forwarded request.
#[derive(Debug)]
pub enum Answer {
    /// Written as [`Frame::Reply`] with [`ReplyPayload::Status`].
    Status(CoreStatus),
    /// Written as [`Frame::Reply`].
    Reply(ReplyPayload),
    /// Written as [`Frame::Error`].
    Error(String),
}

/// What became of a forwarded request.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "an answer is built once per request and written, never stored in bulk"
)]
pub(super) enum Answered {
    Given(Answer),
    Abandoned,
}

/// The one way to answer a forwarded request: answered once
/// ([`Responder::answer`]), or, dropped unanswered, answered "abandoned".
/// Either posts to the plane, which never waits on it.
#[derive(Debug)]
pub struct Responder {
    /// Taken by the answer, so the drop posts only when unanswered.
    to: Option<(Inbox<ToPlane>, Ticket)>,
}

/// Which connection's which request a responder answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ticket {
    pub(super) connection: usize,
    pub(super) request: u64,
}

impl Responder {
    pub(super) fn new(inbox: Inbox<ToPlane>, ticket: Ticket) -> Self {
        Self {
            to: Some((inbox, ticket)),
        }
    }

    /// Answers the request.
    pub fn answer(mut self, answer: Answer) {
        self.post(Answered::Given(answer));
    }

    fn post(&mut self, answered: Answered) {
        let Some((inbox, ticket)) = self.to.take() else {
            return;
        };
        if let Err(unposted) = inbox.send(ToPlane::Answer { ticket, answered }) {
            log_unposted("an answer", &unposted);
        }
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        self.post(Answered::Abandoned);
    }
}

/// Who a broadcast frame goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Audience {
    Speech,
    Events,
}

/// A frame the plane broadcasts, which answers no request: made only by
/// its constructors, each of one kind, with who it goes to.
#[derive(Clone, Debug)]
pub struct Broadcast {
    pub(super) frame: Frame,
    pub(super) audience: Audience,
}

impl Broadcast {
    const fn speech_frame(frame: Frame) -> Self {
        Self {
            frame,
            audience: Audience::Speech,
        }
    }

    /// [`Frame::SpeechQueued`]: an utterance queued.
    #[must_use]
    pub const fn speech_queued(
        utterance: UtteranceId,
        trace_id: TraceId,
        text: String,
        event_observed_at: Option<Time>,
        queued_at: Time,
    ) -> Self {
        Self::speech_frame(Frame::SpeechQueued {
            utterance,
            trace_id,
            text,
            event_observed_at,
            queued_at,
        })
    }

    /// [`Frame::SpeechStarted`].
    #[must_use]
    pub const fn speech_started(utterance: UtteranceId, at: Time) -> Self {
        Self::speech_frame(Frame::SpeechStarted { utterance, at })
    }

    /// [`Frame::SpeechEnded`].
    #[must_use]
    pub const fn speech_ended(utterance: UtteranceId, ending: UtteranceEnding) -> Self {
        Self::speech_frame(Frame::SpeechEnded { utterance, ending })
    }

    /// [`Frame::Sound`].
    #[must_use]
    pub const fn sound(indication: String, at: ToldAt) -> Self {
        let at = Time(at.micros());
        Self::speech_frame(Frame::Sound { indication, at })
    }

    /// [`Frame::SpeechPaused`].
    #[must_use]
    pub const fn speech_paused(paused: bool, at: ToldAt) -> Self {
        let at = Time(at.micros());
        Self::speech_frame(Frame::SpeechPaused { paused, at })
    }

    /// [`Frame::JobStarted`], to event subscribers.
    #[must_use]
    pub const fn job_started(
        trace_id: TraceId,
        at: Time,
        job: String,
        event: Option<String>,
        place: JobPlace,
    ) -> Self {
        Self {
            frame: Frame::JobStarted {
                trace_id,
                at,
                job,
                event,
                place,
            },
            audience: Audience::Events,
        }
    }

    /// [`Frame::OutpostEnded`], to event subscribers.
    #[must_use]
    pub const fn outpost_ended(program: ProcessRun, end: ChildEnd) -> Self {
        Self {
            frame: Frame::OutpostEnded { program, end },
            audience: Audience::Events,
        }
    }

    /// The frame.
    #[must_use]
    pub const fn frame(&self) -> &Frame {
        &self.frame
    }
}

/// What other threads post to the plane.
#[derive(Debug)]
pub(super) enum ToPlane {
    Broadcast(Broadcast),
    Answer {
        ticket: Ticket,
        answered: Answered,
    },
    /// The id of the synthesizer that runs from now on.
    Synthesizer(String),
    /// A finished latency record.
    Latency(LatencyRecord),
    Finish,
}

/// The plane's thread is gone, and what was posted was dropped; or its port
/// refused the wake, and what was posted waits for its next. Either is
/// logged.
#[derive(Debug, PartialEq, Eq)]
pub struct PlaneGone;

/// Where any thread posts what the plane broadcasts and keeps. Never blocks.
#[derive(Clone, Debug)]
pub struct PlaneInbox(pub(super) Inbox<ToPlane>);

impl PlaneInbox {
    /// Posts `broadcast`, which the plane writes to each connection
    /// subscribed to its kind: speech frames to speech subscribers, and to
    /// the startup history while it is kept, the rest to event subscribers.
    ///
    /// # Errors
    ///
    /// The plane's thread is gone, or its port refused the wake.
    pub fn post(&self, broadcast: Broadcast) -> Result<(), PlaneGone> {
        self.send("a frame", ToPlane::Broadcast(broadcast))
    }

    /// Tells the plane that the synthesizer `id` runs from now on, for its
    /// `Status` replies; before the first, they name none.
    ///
    /// # Errors
    ///
    /// The plane's thread is gone, or its port refused the wake.
    pub fn synthesizer(&self, id: String) -> Result<(), PlaneGone> {
        self.send("the synthesizer's name", ToPlane::Synthesizer(id))
    }

    /// Tells the plane a finished latency record, for its `Latency` replies;
    /// before the first, they are empty.
    ///
    /// # Errors
    ///
    /// The plane's thread is gone, or its port refused the wake.
    pub fn latency(&self, record: LatencyRecord) -> Result<(), PlaneGone> {
        self.send("a latency record", ToPlane::Latency(record))
    }

    fn send(&self, what: &str, item: ToPlane) -> Result<(), PlaneGone> {
        self.0.send(item).map_err(|unposted| {
            log_unposted(what, &unposted);
            PlaneGone
        })
    }
}

fn log_unposted(what: &str, unposted: &Unposted<ToPlane>) {
    match unposted {
        Unposted::Gone(_) => {
            log::debug!(
                Category::Control,
                "{what} for the control plane was dropped: its thread has ended"
            );
        }
        Unposted::Wake(error) => {
            log::error!(
                Category::Control,
                %error, "{what} for the control plane waits for its next wake: the port refused this one"
            );
        }
    }
}
