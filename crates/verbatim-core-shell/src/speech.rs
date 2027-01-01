//! Speech as Core's shell has it: what Core asks of its audio thread ([`audio`]), and
//! what it tells Core's inbox and the control plane ([`ToOthers`]). Speech itself, with
//! its thread, its hosts and the mixer, is `verbatim-speech-shell`'s.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use verbatim_control::plane::{Broadcast, PlaneInbox};
use verbatim_core::{Posted, ToAudio};
use verbatim_core_live::process::this_process;
use verbatim_core_live::run::ToldAt;
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::UtteranceId;
use verbatim_protocol::peer::RequestNumber;
use verbatim_protocol::speech::FromSpeech;
use verbatim_recording::extra;
use verbatim_recording::ids::LogId;
use verbatim_recording::recorder::Stamped;
use verbatim_speech::reducer::{ToHosts, ToPlane};
use verbatim_speech_shell::children::HostItem;
use verbatim_speech_shell::{Around, Speech, Told};

use crate::shell::{Inboxes, Item, OutsideInbox, ToCore};

/// The sound file of this Core, of `generation`, in a recording's `folder`.
#[must_use]
pub fn sound_file(folder: &Path, generation: NonZeroU32) -> PathBuf {
    let pid = this_process().into();
    folder.join(extra::sound_file(LogId::Core { pid, generation }))
}

/// Has the audio thread of `speech` do `told`.
pub(crate) fn audio(speech: &mut Speech, told: &ToAudio) {
    match told {
        ToAudio::OpenDevice { request, output } => speech.open_device(*request, output),
        ToAudio::KeepAwake(seconds) => speech.keep_awake(*seconds),
    }
}

/// Core's inbox and the control plane's, as speech tells them. Nothing here waits,
/// and a receiver that has gone means the process is ending.
#[derive(Debug)]
pub(crate) struct ToOthers {
    /// Core's inbox.
    core: OutsideInbox,
    /// The control plane's.
    plane: PlaneInbox,
}

impl ToOthers {
    /// What tells `inboxes`.
    pub(crate) fn new(inboxes: Inboxes<'_>) -> Self {
        Self {
            core: inboxes.core.outside(),
            plane: inboxes.plane.clone(),
        }
    }

    fn broadcast(&self, broadcast: Broadcast) {
        let _ = self.plane.post(broadcast);
    }
}

impl Told for ToOthers {
    /// Speech's own word, its line written, as the item of Core's inbox that the same
    /// line holds.
    fn core(&self, told: Stamped<FromSpeech>) {
        self.core.post(ToCore::Item(told.map(Item::Speech)));
    }

    fn hosts(&self, asked: ToHosts) {
        self.host(HostItem::asked(asked));
    }

    /// Tells the control plane `told`, and the log.
    fn plane(&self, told: ToPlane) {
        match told {
            ToPlane::Started {
                utterance,
                trace,
                at,
            } => {
                log::under(SpanKind::Speech, trace, || {
                    log::debug!(Category::Speech, %utterance, "an utterance's audio started");
                });
                self.broadcast(Broadcast::speech_started(utterance, at));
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
                self.broadcast(Broadcast::speech_ended(utterance, ending));
            }
            ToPlane::Paused { paused, at } => {
                log::debug!(Category::Speech, paused, "speech was paused or resumed");
                self.broadcast(Broadcast::speech_paused(paused, at));
            }
            ToPlane::Latency(record) => {
                let _ = self.plane.latency(*record);
            }
            ToPlane::Synthesizer(synthesizer) => {
                let _ = self.plane.synthesizer(synthesizer.0);
            }
            // The recording's alone.
            ToPlane::Unstarted(_) | ToPlane::SettingRefused { .. } => {}
        }
    }
}

impl Around for ToOthers {
    fn host(&self, item: HostItem) {
        self.core.post(ToCore::Host(item));
    }

    fn sounded(&self, indication: &str, at: ToldAt) {
        self.broadcast(Broadcast::sound(indication.to_owned(), at));
    }

    fn event_ended(&self, ended: UtteranceId) {
        self.core.post(ToCore::EventEnded(ended));
    }

    fn device_opened(&self, request: RequestNumber, opened: bool) {
        self.core
            .send(Item::Posted(Posted::DeviceOpened { request, opened }));
    }
}

#[cfg(test)]
#[path = "speech_tests.rs"]
mod tests;
