//! What the settings pages ask of speech and are answered: the host the
//! Speech page and the Select Synthesizer dialog read and change the
//! synthesizer's settings through, and a setting as the page shows it.
//!
//! Nothing in the product implements [`SpeechSettingsHost`] now: the pages are
//! opened by nothing until Core can change a speech setting while it runs.

use verbatim_log::{self as log, Category};
use verbatim_speech::{SettingDescriptor, SettingId, SettingValue, SynthError, SynthId};

/// One entry in the synthesizer list: id plus display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SynthChoice {
    /// Stable identifier.
    pub id: SynthId,
    /// Human-readable name shown in the Select Synthesizer dialog.
    pub display_name: String,
}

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

/// Speech's answer to a change or a revert: every value the synthesizer
/// has, read back from it, and the number of the latest change applied when
/// they were read ([`SpeechSettingsHost::set_setting`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsAnswer {
    /// The number of the latest change applied, 0 before any.
    pub change: u64,
    /// The driver's values, in descriptor order.
    pub values: Vec<(SettingId, SettingValue)>,
}

/// Takes each [`SettingsAnswer`], on a thread of speech's.
pub type SettingsAnswered = Box<dyn Fn(SettingsAnswer) + Send + Sync>;

/// The live handle the settings GUI uses to inspect and adjust speech.
///
/// Set calls apply to the running synthesizer as soon as speech takes
/// them, so slider drags are audible as they happen (NVDA behavior);
/// `commit` saves what the driver then has to the base profile, and
/// `revert` restores the last committed values, the Cancel path. Each is
/// carried out in order behind every change and switch posted before it, and
/// the values the getters return are the ones last read from the
/// synthesizer.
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

    /// The value of one setting of the active synthesizer, as last read from
    /// it.
    fn setting(&self, id: &SettingId) -> Option<SettingValue>;

    /// Applies a setting to the running synthesizer without persisting it,
    /// as change number `change`, a number the caller raises with each
    /// change it makes. It is answered with every value the synthesizer then
    /// has ([`answer_to`](Self::answer_to)), so a refused or clamped value
    /// comes back as the driver's own.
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

    /// Saves the active synthesizer and the values its driver has, once
    /// everything posted before has been carried out. During a switch it is
    /// carried out after the switch, so what is saved is the synthesizer the
    /// switch ended with.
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

    /// Gives every answer to `answered`, from now on.
    fn answer_to(&self, answered: SettingsAnswered);
}

/// A driver's setting as the settings dialog shows it: its descriptor, and
/// its label parsed once from the descriptor's `label_key`, a value from
/// the driver, as the host takes the driver's settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    descriptor: SettingDescriptor,
    label: SettingLabel,
}

impl Setting {
    /// Parses `descriptor`'s label: a key that is empty or names no message
    /// is the driver's miss, logged here once, and the setting is
    /// [`SettingLabel::Unlabelled`].
    #[must_use]
    pub fn parse(descriptor: SettingDescriptor) -> Self {
        let label = if verbatim_i18n::loader().has(descriptor.label_key()) {
            SettingLabel::Message
        } else {
            log::warning!(
                Category::Synthesizers,
                setting = %descriptor.id(),
                key = descriptor.label_key(),
                "a synthesizer's setting names no label message; it is shown by its id"
            );
            SettingLabel::Unlabelled
        };
        Self { descriptor, label }
    }

    /// The driver's descriptor.
    #[must_use]
    pub fn descriptor(&self) -> &SettingDescriptor {
        &self.descriptor
    }

    /// The parsed label.
    #[must_use]
    pub fn label(&self) -> &SettingLabel {
        &self.label
    }

    /// The control's label as shown: the label's message, or the setting's
    /// id when it has none.
    #[must_use]
    pub fn label_text(&self) -> String {
        match &self.label {
            SettingLabel::Message => verbatim_i18n::loader().get(self.descriptor.label_key()),
            SettingLabel::Unlabelled => self.descriptor.id().to_string(),
        }
    }
}

/// A setting's label, parsed from the driver's `label_key`, which its
/// [`Setting`]'s descriptor holds. Only [`Setting::parse`] pairs one with a
/// descriptor, as the setting's fields are private.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingLabel {
    /// The key names a message of Verbatim's own.
    Message,
    /// The key is empty or names no message: the setting is shown by its
    /// id.
    Unlabelled,
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// A key naming a message is parsed into it once; an empty key and one
    /// naming no message are unlabelled, shown by the setting's id.
    #[test]
    fn a_label_key_is_parsed_once_into_a_message_or_unlabelled() {
        let toggle = |label_key: &str| {
            Setting::parse(SettingDescriptor::Toggle {
                id: SettingId::new("rate-boost"),
                label_key: label_key.to_owned(),
            })
        };
        let labelled = toggle("setting-rate-boost");
        assert_eq!(labelled.label(), &SettingLabel::Message);
        assert_eq!(labelled.label_text(), "Rate boos&t");
        for key in ["", "no-such-message"] {
            let unlabelled = toggle(key);
            assert_eq!(unlabelled.label(), &SettingLabel::Unlabelled, "{key:?}");
            assert_eq!(unlabelled.label_text(), "rate-boost", "{key:?}");
        }
    }

    /// A switch request dropped unanswered still tells its asker the switch
    /// failed, so a mark set while it is under way clears.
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
