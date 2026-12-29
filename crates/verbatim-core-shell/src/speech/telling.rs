//! What speech's thread tells beyond itself: Core, the control plane and the
//! recording.

use verbatim_control::plane::{Broadcast, PlaneInbox};
use verbatim_control::protocol::LatencyRecord;
use verbatim_core_shell_logic::speech::{self, DroppedAudio, Played, Unplayed};
use verbatim_live::core_shell::door::run::ToldAt;
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::UtteranceId;
use verbatim_protocol::peer::Time;
use verbatim_recording::line::Recorded;
use verbatim_recording::recorder::{Carrier, Observed, SpeechLines as _, Stamped, carrier};
use verbatim_speech::reducer::{ToHosts, ToPlane};

use super::children::{HostInbox, HostItem};
use crate::shell::{self, Item, OutsideInbox};

/// Where what speech tells goes. Nothing here waits, and a receiver that has
/// gone means the process is ending.
pub trait Told: Send {
    /// Core's inbox.
    fn core(&self, told: Stamped<Item>);
    /// Core's thread, for a host's process.
    fn hosts(&self, asked: ToHosts);
    /// The control plane's subscribers.
    fn broadcast(&self, broadcast: Broadcast);
    /// The control plane, of a finished latency record.
    fn latency(&self, record: LatencyRecord);
    /// The control plane, of the synthesizer that runs.
    fn synthesizer(&self, id: String);
}

/// The product's.
#[derive(Clone)]
pub struct ToOthers {
    /// Core's inbox.
    core: OutsideInbox,
    /// Where Core's thread takes what is asked of the hosts.
    hosts: HostInbox,
    /// The control plane's.
    plane: PlaneInbox,
}

impl ToOthers {
    /// Core's inbox, what Core's thread takes of the hosts, and the plane's.
    #[must_use]
    pub const fn new(core: OutsideInbox, hosts: HostInbox, plane: PlaneInbox) -> Self {
        Self { core, hosts, plane }
    }

    /// Core's exit, which waits for it, of the end of an event's sound or words.
    pub(super) fn event_ended(&self, ended: UtteranceId) {
        self.core.post(shell::ToCore::EventEnded(ended));
    }
}

impl std::fmt::Debug for ToOthers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ToOthers")
    }
}

impl Told for ToOthers {
    fn core(&self, told: Stamped<Item>) {
        self.core.post(shell::ToCore::Item(told));
    }

    fn hosts(&self, asked: ToHosts) {
        (self.hosts)(HostItem::asked(asked));
    }

    fn broadcast(&self, broadcast: Broadcast) {
        let _ = self.plane.post(broadcast);
    }

    fn latency(&self, record: LatencyRecord) {
        let _ = self.plane.latency(record);
    }

    fn synthesizer(&self, id: String) {
        let _ = self.plane.synthesizer(id);
    }
}

/// Speech's lines of the recording that hold no hand-off.
pub(super) struct Lines(pub(super) Carrier<carrier::Speech>);

impl Lines {
    /// Writes the `speech` line that `line` gives.
    pub(super) fn observe(&self, line: impl FnOnce() -> Result<Recorded, serde_json::Error>) {
        self.0.observe(|| line().map(Observed::Speech));
    }

    /// Tells that a sound in the utterance `utterance`, or outside one of that
    /// number, was not played.
    pub(super) fn unplayed(&self, utterance: UtteranceId, indication: &str, why: &str) {
        log::warning!(Category::Speech, %utterance, indication, why, "a sound was not played");
        self.observe(|| {
            let line = Unplayed {
                indication: indication.to_owned(),
                utterance,
                why: why.to_owned(),
            };
            Recorded::of(speech::UNPLAYED, &line)
        });
    }

    /// Writes the line of a run of dropped audio that is over.
    pub(super) fn dropped(&self, run: Option<DroppedAudio>) {
        if let Some(run) = run {
            self.observe(|| Recorded::of(speech::AUDIO_DROPPED, &run));
        }
    }

    /// Tells that the mixer took an event's sound, of `indication`, at `at`.
    pub(super) fn sound(&self, indication: &str, at: ToldAt, to: &dyn Told) {
        self.observe(|| {
            let line = Played {
                at: Time(at.micros()),
                indication: indication.to_owned(),
            };
            Recorded::of(speech::SOUND, &line)
        });
        to.broadcast(Broadcast::sound(indication.to_owned(), at));
    }
}

/// Tells the control plane `told` by `to`, and the log.
pub(super) fn plane(told: ToPlane, to: &dyn Told) {
    match told {
        ToPlane::Started {
            utterance,
            trace,
            at,
        } => {
            log::under(SpanKind::Speech, trace, || {
                log::debug!(Category::Speech, %utterance, "an utterance's audio started");
            });
            to.broadcast(Broadcast::speech_started(utterance, at));
        }
        ToPlane::Ended {
            utterance,
            trace,
            ending,
            at: _,
        } => {
            log::under(SpanKind::Speech, trace, || {
                log::debug!(Category::Speech, %utterance, ?ending, "an utterance ended");
            });
            to.broadcast(Broadcast::speech_ended(utterance, ending));
        }
        ToPlane::Paused { paused, at } => {
            log::debug!(Category::Speech, paused, "speech was paused or resumed");
            to.broadcast(Broadcast::speech_paused(paused, at));
        }
        ToPlane::Latency(record) => to.latency(*record),
        ToPlane::Synthesizer(synthesizer) => to.synthesizer(synthesizer.0),
        // The recording's alone.
        ToPlane::Unstarted(_) | ToPlane::SettingRefused { .. } => {}
    }
}
