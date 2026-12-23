//! Speech pipeline (decisions D12, D17 and D18).
//!
//! Stages in order: utterance, rendering on its caller's thread (the
//! [`Renderer`]'s theme and language make it a [`SpeechSequence`] of words and
//! sounds), the queue, silence trimming, synth driver, PCM, and the audio mixer, which plays the sounds at their places
//! and reports when each utterance is heard (decision D17). The
//! seams are the synchronous [`SynthDriver`] contract, the data-driven
//! [`SettingDescriptor`] model mirroring NVDA's driver settings, the
//! [`SpeechEvents`] observer, and the [`SpeechSettingsHost`] handle the GUI
//! talks to.
//!
//! Tier: logic; it runs in Core's process. The replay runs `render` and `theme` as Core's shell does, and no other part. The manager starts the mixer and two threads: the queue thread, which takes every event from one inbox, and the synth thread, which owns the driver. Start reading at `render`, then `theme`, `manager` and `inbox`.
//!
//! - A `SynthDriver` is synchronous and only produces PCM, so a Wasm component or the synthesizer host can implement it unchanged; Verbatim owns all threading and the mixer plays the audio. A driver that does not place marks never sees one, and one that does not change pitch never sees a pitch change.
//! - Only the reducer speaks: `SpeakToken` is `Send` but not `Sync`, and its fields are private.
//! - What is heard is only what a [`Renderer`] made: a [`Handed`] utterance, whose line holds its sequence whole, and an [`EventSound`], made once as its line is written, so a word or a sound that the replay does not compare does not compile. The one other lane is [`PreviewLane`], the theme dialog's.
//! - Every event the queue thread takes comes through one first-in, first-out inbox, whose order the key fence depends on (`inbox.rs`).
//! - An utterance the inbox gives back ends `Failed` on the caller's thread and is never reported queued, so say-all reads on past it and a waiter returns at once.
//! - [`reducer`] holds the decisions of the pipeline that replaces the manager, the inbox and the driver threads: one pure step, whose module docs say how it works. Nothing runs it yet, so `hosting`'s messages, the trimming and Core's shell's latency ledger each have a second form there until speech runs on it.
//! - The rewrite's Core names its own utterances, and the manager's ids start in a range apart, so the two never meet.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]

mod driver;
mod events;
mod host;
pub mod hosting;
mod inbox;
mod manager;
pub mod reducer;
mod registry;
mod render;
mod settings;
pub mod ssml;
mod theme;
mod trim;

pub use driver::{
    Boundary, CancelToken, CancelWake, IndexMark, SoundCue, SpeechItem, SpeechSequence,
    SynthDriver, SynthError, SynthSink, SynthTiming,
};
pub use events::{SpeechEvents, SpeechFault};
pub use host::{SettingsHost, SpeechSettingsStore};
pub use inbox::{QueueItem, SpeechInbox, SpeechInboxTaker, channel_inbox};
pub use manager::{
    CoreCommand, EarconHeard, PreviewLane, SpeakToken, SpeechControl, SpeechManager,
    SpeechManagerConfig,
};
pub use registry::{SynthFactory, SynthRegistry};
pub use render::{Event, EventSound, Handed, Renderer};
pub use settings::{
    Setting, SettingDescriptor, SettingId, SettingLabel, SettingValue, SynthChoice, SynthId,
};
pub use theme::ActiveTheme;
pub use trim::quiet_frames;

/// Takes the outcome of [`SpeechSettingsHost::switch_synthesizer`]: a
/// responder, so that a path that drops the request still answers it, as
/// a failed switch ([`switch_done`]).
pub type SwitchDone = verbatim_model::responder::Responder<Result<(), SynthError>>;

/// A [`SwitchDone`] that hands its outcome to `done`: the switch's own, or,
/// when the request is dropped unanswered, [`SynthError::Unavailable`], so
/// whoever waits on a switch hears its end on every path.
pub fn switch_done(done: impl FnOnce(Result<(), SynthError>) + Send + 'static) -> SwitchDone {
    verbatim_model::responder::Responder::new(move |outcome| {
        done(outcome.unwrap_or_else(|| {
            Err(SynthError::Unavailable(
                "the switch was dropped unanswered".to_owned(),
            ))
        }));
    })
}

/// The synth thread's answer to a change or a revert: every value the
/// driver has, read back from it, and the number of the latest change the
/// synth thread had applied when it read them
/// ([`SpeechSettingsHost::set_setting`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsAnswer {
    /// The number of the latest change applied, 0 before any.
    pub change: u64,
    /// The driver's values, in descriptor order.
    pub values: Vec<(SettingId, SettingValue)>,
}

/// Takes each [`SettingsAnswer`], on the synth thread.
pub type SettingsAnswered = Box<dyn Fn(SettingsAnswer) + Send + Sync>;

/// The live handle the settings GUI uses to inspect and adjust speech.
///
/// Set calls apply to the running synthesizer as soon as the synth thread
/// takes them, so slider drags are audible as they happen (NVDA behavior);
/// `commit` saves what the driver then has to the base profile, and
/// `revert` restores the last committed values, the Cancel path. Each is
/// carried out on the synth thread, in order behind every change and
/// switch posted before it, and the values the getters return are the ones
/// the synth thread last read from the driver.
pub trait SpeechSettingsHost: Send + Sync {
    /// Every installed synthesizer, in display order.
    fn synthesizers(&self) -> Vec<SynthChoice>;

    /// The active synthesizer.
    fn active_synthesizer(&self) -> SynthChoice;

    /// Starts switching the active synthesizer to `id`, applying its
    /// persisted settings, and returns at once: nothing waits for the new
    /// synthesizer to start. `done` is called with the outcome, on another
    /// thread, once the switch has finished: `Ok` once the new synthesizer
    /// is active and this host describes it, or [`SynthError::Unavailable`]
    /// when it cannot be started, including a synthesizer host that does
    /// not answer within its time limit, and then the previous synthesizer
    /// stays active.
    fn switch_synthesizer(&self, id: &SynthId, done: SwitchDone);

    /// The active synthesizer's settings, in display order, each with its
    /// label parsed once.
    fn settings(&self) -> Vec<Setting>;

    /// The value of one setting of the active synthesizer, as the synth
    /// thread last read it from the driver.
    fn setting(&self, id: &SettingId) -> Option<SettingValue>;

    /// Applies a setting to the running synthesizer without persisting it,
    /// as change number `change`, a number the caller raises with each
    /// change it makes. The synth thread answers it with every value the
    /// driver then has ([`answer_to`](Self::answer_to)), so a refused or
    /// clamped value comes back as the driver's own.
    ///
    /// # Errors
    ///
    /// Returns [`SynthError::Setting`] when the value is out of range or
    /// unknown to the driver's descriptors, and
    /// [`SynthError::Unavailable`] when the pipeline has stopped.
    fn set_setting(
        &self,
        id: &SettingId,
        value: SettingValue,
        change: u64,
    ) -> Result<(), SynthError>;

    /// Saves the active synthesizer and the values its driver has, once the
    /// synth thread has carried out everything posted before. During a
    /// switch it is carried out after the switch, so what is saved is the
    /// synthesizer the switch ended with.
    ///
    /// # Errors
    ///
    /// Returns [`SynthError::Unavailable`] when the pipeline has stopped.
    fn commit(&self) -> Result<(), SynthError>;

    /// Restores the active synthesizer's committed values, discarding
    /// uncommitted live changes, and answers with the driver's values.
    /// During a switch it is carried out after the switch: a synthesizer
    /// that started has its own saved values as its committed ones, and
    /// after a switch that failed the previous synthesizer's committed
    /// values are restored.
    fn revert(&self);

    /// Gives every answer of the synth thread to `answered`, from now on.
    fn answer_to(&self, answered: SettingsAnswered);
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// A switch request dropped unanswered, as a queue thread that drops it
    /// does, still tells its asker the switch failed, so a mark set while
    /// it is under way clears.
    #[test]
    fn a_switch_dropped_unanswered_answers_that_it_failed() {
        let outcomes = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&outcomes);
        let done = switch_done(move |outcome| kept.lock().expect("outcomes").push(outcome));
        drop(done);
        assert_eq!(
            *outcomes.lock().expect("outcomes"),
            [Err(SynthError::Unavailable(
                "the switch was dropped unanswered".to_owned()
            ))]
        );
    }
}
