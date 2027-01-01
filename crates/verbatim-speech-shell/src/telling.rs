//! What speech tells beyond itself: whoever started it, and the recording.

use verbatim_core_live::speech::ToldAt;
use verbatim_log::{self as log, Category};
use verbatim_model::UtteranceId;
use verbatim_protocol::peer::{RequestNumber, Time};
use verbatim_protocol::speech::FromSpeech;
use verbatim_recording::line::Recorded;
use verbatim_recording::recorder::{
    Carrier, Observed, Recorder, SpeechLines as _, Stamped, carrier,
};
use verbatim_speech::reducer::{ToHosts, ToPlane};
use verbatim_speech::thread::{self, DroppedAudio, Played, Unplayed};

use crate::children::HostItem;

/// Where what speech's thread tells goes. Nothing here waits, and a receiver that
/// has gone means the process is ending.
pub trait Told: Send + Sync {
    /// Core, of what its line is written of.
    fn core(&self, told: Stamped<FromSpeech>);
    /// Whoever holds the hosts' processes
    /// ([`HostChildren`](crate::children::HostChildren)).
    fn hosts(&self, asked: ToHosts);
    /// Whoever listens from outside Verbatim, of what its line is written of.
    fn plane(&self, told: ToPlane);
}

/// Where what [`Speech`](crate::Speech) tells besides goes, by [`Told`]'s rules.
pub trait Around: Told {
    /// The thread that holds [`Speech`](crate::Speech), which gives it to
    /// [`Speech::host`](crate::Speech::host).
    fn host(&self, item: HostItem);
    /// Whoever listens from outside Verbatim: the mixer took an event's sound, of
    /// `indication`, at `at`.
    fn sounded(&self, indication: &str, at: ToldAt);
    /// The thread that holds [`Speech`](crate::Speech), which gives it to
    /// [`Speech::event_ended`](crate::Speech::event_ended): the sound or words of an
    /// event ended.
    fn event_ended(&self, ended: UtteranceId);
    /// Core: whether the device that `request` asked for `opened`.
    fn device_opened(&self, request: RequestNumber, opened: bool);
}

/// Speech's lines of the recording that hold no hand-off.
pub(crate) struct Lines(Carrier<carrier::Speech>);

impl Lines {
    /// Those `recorder` writes.
    pub(crate) fn new(recorder: &'static Recorder) -> Self {
        Self(Carrier::of(recorder))
    }

    /// Writes the `speech` line that `line` gives.
    pub(crate) fn observe(&self, line: impl FnOnce() -> Result<Recorded, serde_json::Error>) {
        self.0.observe(|| line().map(Observed::Speech));
    }

    /// Tells that a sound in the utterance `utterance`, or outside one of that
    /// number, was not played.
    pub(crate) fn unplayed(&self, utterance: UtteranceId, indication: &str, why: &str) {
        log::warning!(Category::Speech, %utterance, indication, why, "a sound was not played");
        self.observe(|| {
            let line = Unplayed {
                indication: indication.to_owned(),
                utterance,
                why: why.to_owned(),
            };
            Recorded::of(thread::UNPLAYED, &line)
        });
    }

    /// Writes the line of a run of dropped audio that is over.
    pub(crate) fn dropped(&self, run: Option<DroppedAudio>) {
        if let Some(run) = run {
            self.observe(|| Recorded::of(thread::AUDIO_DROPPED, &run));
        }
    }

    /// Tells that the mixer took an event's sound, of `indication`, at `at`.
    pub(crate) fn sound(&self, indication: &str, at: ToldAt, to: &dyn Around) {
        self.observe(|| {
            let line = Played {
                at: Time(at.micros()),
                indication: indication.to_owned(),
            };
            Recorded::of(thread::SOUND, &line)
        });
        to.sounded(indication, at);
    }
}
