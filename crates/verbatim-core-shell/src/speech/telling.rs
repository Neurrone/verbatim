//! What speech's thread tells beyond itself: Core, the control plane and the
//! recording.

use serde::Serialize;
use serde_json::json;
use verbatim_control::plane::{Broadcast, PlaneInbox};
use verbatim_control::protocol::LatencyRecord;
use verbatim_core_rewrite::SpeechProgress;
use verbatim_live::core_shell::door::run::ToldAt;
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::{UtteranceEnding, UtteranceId};
use verbatim_recording::line::Recorded;
use verbatim_recording::recorder::{Carrier, Hands, Observed, SpeechLines as _, Stamped, carrier};
use verbatim_speech::SpeechFault;
use verbatim_speech::reducer::{ToCore, ToHosts, ToPlane};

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
}

impl std::fmt::Debug for ToOthers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ToOthers")
    }
}

impl Told for ToOthers {
    fn core(&self, told: Stamped<Item>) {
        let _ = self.core.inbox().send(shell::ToCore::Item(told));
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

/// The item of Core's inbox that tells it `told`.
fn cores(told: ToCore) -> Item {
    match told {
        ToCore::Mark {
            utterance,
            mark,
            reached,
        } => Item::Spoke(SpeechProgress::Mark {
            utterance: utterance.id(),
            mark,
            reached,
        }),
        ToCore::Ended(utterance) => Item::Spoke(SpeechProgress::Ended {
            utterance: utterance.id(),
        }),
        ToCore::SpeechApplied { request, running } => Item::SpeechApplied { request, running },
        ToCore::NoSpeech(tried) => Item::NoSpeech(tried),
    }
}

/// Speech's lines of the recording that hold no hand-off.
pub(super) struct Lines(pub(super) Carrier<carrier::Speech>);

impl Lines {
    fn line<T: Serialize>(&self, what: &str, item: &T) {
        self.0
            .observe(|| Recorded::of(what, item).map(Observed::Speech));
    }

    /// Tells Core `told`, a mark after its line, in the turn `by`.
    pub(super) fn core(&self, told: ToCore, by: &impl Hands, to: &dyn Told) {
        if let ToCore::Mark {
            utterance,
            mark,
            reached,
        } = &told
        {
            log::debug!(Category::Speech, utterance = %utterance.id(), mark = mark.0, "a mark was reached");
            let line = json!({"utterance": utterance, "mark": mark, "at": reached.0});
            self.line("mark", &line);
        }
        to.core(by.send(cores(told)));
    }

    /// Tells the plane `told`, after its line.
    pub(super) fn plane(&self, told: ToPlane, to: &dyn Told) {
        match told {
            ToPlane::Started {
                utterance,
                trace,
                at,
            } => {
                log::under(SpanKind::Speech, trace, || {
                    log::debug!(Category::Speech, %utterance, "an utterance's audio started");
                });
                self.line("start", &json!({"utterance": utterance, "at": at.0}));
                to.broadcast(Broadcast::speech_started(utterance, at));
            }
            ToPlane::Ended {
                utterance,
                trace,
                ending,
                at,
            } => {
                log::under(SpanKind::Speech, trace, || {
                    log::debug!(Category::Speech, %utterance, ?ending, "an utterance ended");
                });
                let what = match &ending {
                    UtteranceEnding::Completed => "end",
                    UtteranceEnding::Cancelled => "cut",
                    UtteranceEnding::Failed(_) => "failed",
                };
                let line = json!({"utterance": utterance, "ending": ending, "at": at.0});
                self.line(what, &line);
                to.broadcast(Broadcast::speech_ended(utterance, ending));
            }
            ToPlane::Paused { paused, at } => {
                self.line("paused", &json!({"paused": paused, "at": at.0}));
                log::debug!(Category::Speech, paused, "speech was paused or resumed");
                to.broadcast(Broadcast::speech_paused(paused, ToldAt::now()));
            }
            ToPlane::Latency(record) => {
                self.line("latency", &record);
                to.latency(*record);
            }
            ToPlane::Synthesizer(synthesizer) => {
                self.line("synthesizer", &synthesizer);
                to.synthesizer(synthesizer.0);
            }
            ToPlane::Unstarted(unstarted) => self.fault(&SpeechFault::Unstarted {
                synth: &unstarted.synthesizer,
                step: &unstarted.step,
                why: unstarted.why.clone(),
            }),
            ToPlane::SettingRefused {
                synthesizer,
                setting,
                why,
            } => self.fault(&SpeechFault::SettingRefused {
                synth: synthesizer,
                setting: &setting,
                why,
            }),
        }
    }

    /// Tells that a sound in the utterance `utterance`, or outside one of that
    /// number, was not played.
    pub(super) fn unplayed(&self, utterance: UtteranceId, indication: &str, why: String) {
        log::warning!(Category::Speech, %utterance, indication, why, "a sound was not played");
        self.fault(&SpeechFault::SoundUnplayed {
            utterance,
            indication,
            why,
        });
    }

    /// Tells that the mixer took an event's sound, of `indication`, at `at`.
    pub(super) fn sound(&self, indication: &str, at: ToldAt, to: &dyn Told) {
        self.line(
            "sound",
            &json!({"indication": indication, "at": at.micros()}),
        );
        to.broadcast(Broadcast::sound(indication.to_owned(), at));
    }

    fn fault(&self, fault: &SpeechFault<'_>) {
        self.line("fault", fault);
    }
}
