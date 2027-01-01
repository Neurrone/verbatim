//! The controls of the running synthesizer's own settings, made from what it
//! describes of them. Each is tried as it is changed, so that it is heard.

use verbatim_log::{self as log, Category};
use verbatim_model::synth::{RunningSynth, Setting, SettingId, SynthId};
use verbatim_settings::ConfigValue;
use verbatim_settings::dialog::{ChangeNumber, Choice, FromDialog, SettingAt, Words};
use verbatim_settings::pages::{Control, Kind};

use super::Held;

/// A value Core was asked to have heard and has not answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Tried {
    /// The try's number.
    pub(super) number: ChangeNumber,
    value: ConfigValue,
}

/// The control of one setting of the running synthesizer's own.
#[derive(Debug)]
pub(super) struct Own {
    /// The synthesizer.
    synthesizer: SynthId,
    /// The setting.
    setting: SettingId,
    /// Its control.
    pub(super) held: Held<Tried>,
}

/// The label of the control of `own`: its message's words, or its id where its
/// key names no message. As NVDA's, one shown before its control ends in a colon, and
/// a check box's does not (`nvda/source/gui/settingsDialogs.py`, `AutoSettingsMixin`).
fn label(own: &Setting) -> Words {
    let words = verbatim_i18n::message(own.label_key());
    let words = words.unwrap_or_else(|| own.which().to_string());
    Words::Text(match own {
        Setting::Number { .. } | Setting::Choice { .. } => format!("{words}:"),
        Setting::Toggle { .. } => words,
    })
}

/// What the control of `own` explains, by the setting's id, the same for every
/// synthesizer that has it.
fn explains(own: &Setting) -> Option<Words> {
    let message = match own.which().0.as_str() {
        "inflection" => "setting-inflection-explained",
        _ => return None,
    };
    Some(Words::Message(message.into()))
}

/// A control for each setting of `running`, in its order, with the setting.
fn controls(running: &RunningSynth) -> impl Iterator<Item = (Control, &Setting)> {
    running.settings.iter().map(|own| {
        let kind = match own {
            Setting::Number {
                min,
                max,
                small_step,
                large_step,
                ..
            } => Kind::Number {
                least: *min,
                most: *max,
                step: *small_step,
                large_step: *large_step,
            },
            Setting::Choice { options, .. } => {
                let options = options.iter().map(|(value, label)| Choice {
                    value: value.clone(),
                    label: Words::Text(label.clone()),
                });
                Kind::Choice(options.collect())
            }
            Setting::Toggle { .. } => Kind::Check,
        };
        let control = Control {
            setting: SettingAt::of_synthesizer(&running.synthesizer, own.which()),
            label: label(own),
            explains: explains(own),
            off_while: None,
            asks: None,
            kind,
        };
        (control, own)
    })
}

/// The controls of `running`, showing its values.
pub(super) fn of(running: &RunningSynth) -> Vec<Own> {
    for own in &running.settings {
        let key = own.label_key();
        if !verbatim_i18n::loader().has(key) {
            log::warning!(
                Category::Synthesizers,
                setting = %own.which(),
                key,
                "a synthesizer's setting names no label message; it is shown by its id"
            );
        }
    }
    controls(running)
        .map(|(control, own)| Own {
            synthesizer: running.synthesizer.clone(),
            setting: own.which().clone(),
            held: Held::new(&control, &[], Some(&own.value().into())),
        })
        .collect()
}

/// Has `own` show what `running` has, once the changes up to `answered` are: whether
/// they were made anew, since another synthesizer runs.
pub(super) fn show(
    own: &mut Vec<Own>,
    running: &RunningSynth,
    answered: Option<ChangeNumber>,
) -> bool {
    let now: Vec<_> = controls(running).collect();
    let before = own.iter().map(|own| &own.held.control);
    if !now.iter().map(|(control, _)| control).eq(before) {
        *own = of(running);
        return true;
    }
    for (own, (_, setting)) in own.iter_mut().zip(now) {
        own.held.show(Some(&setting.value().into()));
        own.held.settle(answered);
    }
    false
}

impl Held<Tried> {
    /// The value the control shows.
    pub(super) fn value(&self) -> Option<&ConfigValue> {
        let tried = self.change.as_ref().map(|tried| &tried.value);
        tried.or(self.core.as_ref())
    }

    /// Its try is no longer waited for once a change of its number or a later one is
    /// answered.
    pub(super) fn settle(&mut self, answered: Option<ChangeNumber>) {
        self.change = self
            .change
            .take()
            .filter(|tried| answered < Some(tried.number));
    }
}

impl Own {
    /// The user moved its widget to `position`: the change to try, numbered by
    /// `number`; none while a try of that value is waited for, as at the end of a slider
    /// an arrow is held at. A value that was answered is tried again, since the ring
    /// may have changed it, of which the dialog is not told.
    pub(super) fn tries(
        &mut self,
        position: i32,
        number: impl FnOnce() -> ChangeNumber,
    ) -> Option<FromDialog> {
        let value = self.held.value_at(position)?;
        if self
            .held
            .change
            .as_ref()
            .is_some_and(|tried| tried.value == value)
        {
            return None;
        }
        let number = number();
        self.held.change = Some(Tried {
            number,
            value: value.clone(),
        });
        Some(FromDialog::Try {
            number,
            synthesizer: self.synthesizer.clone(),
            setting: self.setting.clone(),
            value,
        })
    }
}
