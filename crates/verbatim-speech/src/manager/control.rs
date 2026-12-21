//! What the queue thread is told, and the handle that cuts speech off, pauses
//! it and drops what is stale.

use std::sync::Arc;

use verbatim_model::{KeySeq, Utterance, UtteranceEnding, UtteranceId};
use verbatim_recording::recorder::Hands;

use crate::SwitchDone;
use crate::driver::SpeechSequence;
use crate::inbox::{self, SpeechInbox};
use crate::settings::{SettingId, SettingValue, SynthId};

/// Commands the queue thread accepts, from the manager, the settings host, and
/// (as `SynthFinished`) the synth thread itself. A reply or a closure is
/// no content of its line.
#[derive(serde::Serialize)]
pub(crate) enum QueueEvent {
    /// Speak an utterance, caused by the key press numbered as given, if a
    /// key press caused it ([`SpeechManager::speak_for_key`](super::SpeechManager::speak_for_key)).
    Speak(UtteranceId, Box<Utterance>, Option<KeySeq>),
    /// Apply a setting, as the settings GUI's change number `change`.
    ApplySetting {
        id: SettingId,
        value: SettingValue,
        change: u64,
    },
    /// Save the active synthesizer and its driver's values.
    Commit,
    /// Restore the committed values.
    Revert,
    SwitchSynth {
        id: SynthId,
        #[serde(skip)]
        reply: SwitchDone,
    },
    /// Run this on the synth thread once it has carried out everything
    /// handed to it before.
    Settle(#[serde(skip)] Box<dyn FnOnce() + Send>),
    SynthFinished,
    /// Cancel everything, as a key press does; the key press's number, when
    /// a key press cancels, fences off speech earlier presses cause that
    /// arrives after it ([`SpeechControl::cancel_through`]).
    Cancel(Option<KeySeq>),
    /// Pause speech, or resume it when paused.
    TogglePause,
    /// Drop these utterances wherever they still are
    /// ([`SpeechControl::drop_utterances`]).
    Drop(Vec<UtteranceId>),
    /// The mixer ended an utterance it had been handed, as `ending` says.
    Ended(UtteranceId, UtteranceEnding),
    /// Run this once every event sent before it has been handled.
    AfterQueued(#[serde(skip)] Box<dyn FnOnce() + Send>),
    Shutdown,
}

/// Every command goes to the speech queue, whoever gives it.
impl verbatim_recording::recorder::HandOff for QueueEvent {
    fn route(&self) -> verbatim_recording::recorder::route::Route {
        verbatim_recording::recorder::route::Route::ToSpeech
    }
}

/// A handle for cutting speech off, from any thread, without blocking:
/// what a key press and a focus change use. Cheap to clone. Each call is
/// one post to the speech queue's inbox, which in Verbatim takes no lock.
#[derive(Clone)]
pub struct SpeechControl {
    pub(super) inbox: Arc<dyn SpeechInbox>,
}

impl SpeechControl {
    /// Cancels current and queued speech, and ends a pause, its line written
    /// by `by`.
    pub fn cancel(&self, by: &impl Hands) {
        let _ = inbox::post(&*self.inbox, QueueEvent::Cancel(None), by);
    }

    /// Posts a key press's cancel for key press `key`
    /// ([`QueueItem::cancel_through`](crate::inbox::QueueItem::cancel_through)).
    ///
    /// Returns whether the queue's inbox took the cancel; one given back,
    /// refused or with the queue gone ([`is_open`](Self::is_open) says
    /// which), is the caller's to post again or drop.
    #[must_use]
    pub fn cancel_through(&self, key: KeySeq) -> bool {
        inbox::post_outside(&*self.inbox, QueueEvent::Cancel(Some(key))).is_ok()
    }

    /// Whether the speech queue still takes what is posted
    /// ([`SpeechInbox::is_open`]).
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.inbox.is_open()
    }

    /// Pauses speech where it is, or resumes it when paused.
    ///
    /// Returns whether the queue's inbox took the toggle; one given back,
    /// as with [`cancel_through`](Self::cancel_through), is the caller's
    /// to post again or drop.
    #[must_use]
    pub fn toggle_pause(&self) -> bool {
        inbox::post_outside(&*self.inbox, QueueEvent::TogglePause).is_ok()
    }

    /// Drops the utterances `ids`, each where the queue still holds it, as
    /// NVDA's speech manager drops cancelled speech: one waiting in a lane
    /// ends cancelled, unspoken; and when one has been handed to the
    /// synthesizer and the mixer, everything handed on is stopped, speech
    /// handed on after it included, where NVDA speaks that
    /// speech again (`docs/parity/focus-events.md`, "When speech is cut
    /// off"). An id the queue no longer holds is ignored. Its line is written
    /// by `by`.
    pub fn drop_utterances(&self, ids: Vec<UtteranceId>, by: &impl Hands) {
        let _ = inbox::post(&*self.inbox, QueueEvent::Drop(ids), by);
    }
}

/// A sequence waiting in a lane.
pub(super) struct Waiting {
    pub(super) sequence: SpeechSequence,
}
