//! The controls of the running synthesizer's own settings, made from what it
//! describes of them. Each is tried as it is changed, so that it is heard.

use verbatim_config::ConfigValue;
use verbatim_config::dialog::{Change, ChangeNumber, Choice, SettingAt, Words};
use verbatim_config::pages::{Control, Kind};
use verbatim_log::{self as log, Category};
use verbatim_model::synth::{RunningSynth, SettingDescriptor};

use super::Held;

/// A value Core was asked to have heard and has not answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Tried {
    /// The try's number.
    pub(super) number: ChangeNumber,
    value: ConfigValue,
}

/// The label of the control of `descriptor`: its message's words, or its id where its
/// key names no message. As NVDA's, one shown before its control ends in a colon, and
/// a check box's does not (`nvda/source/gui/settingsDialogs.py`, `AutoSettingsMixin`).
fn label(descriptor: &SettingDescriptor) -> Words {
    let words = verbatim_i18n::message(descriptor.label_key());
    let words = words.unwrap_or_else(|| descriptor.id().to_string());
    Words::Text(match descriptor {
        SettingDescriptor::Numeric { .. } | SettingDescriptor::Choice { .. } => {
            format!("{words}:")
        }
        SettingDescriptor::Toggle { .. } => words,
    })
}

/// A control for each setting `running` describes, in its order.
fn controls(running: &RunningSynth) -> impl Iterator<Item = Control> {
    running.settings.iter().map(|descriptor| {
        let kind = match descriptor {
            SettingDescriptor::Numeric {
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
            SettingDescriptor::Choice { options, .. } => {
                let options = options.iter().map(|(value, label)| Choice {
                    value: value.clone(),
                    label: Words::Text(label.clone()),
                });
                Kind::Choice(options.collect())
            }
            SettingDescriptor::Toggle { .. } => Kind::Check,
        };
        Control {
            setting: SettingAt::of_synthesizer(&running.synthesizer, descriptor.id()),
            label: label(descriptor),
            explains: None,
            off_while: None,
            asks: None,
            kind,
        }
    })
}

/// The value of each of its settings.
fn values(running: &RunningSynth) -> Vec<(SettingAt, ConfigValue)> {
    let values = running.values.iter().map(|(id, value)| {
        let setting = SettingAt::of_synthesizer(&running.synthesizer, id);
        (setting, ConfigValue::from(value.clone()))
    });
    values.collect()
}

/// The controls of `running`, showing its values.
pub(super) fn of(running: &RunningSynth) -> Vec<Held<Tried>> {
    for descriptor in &running.settings {
        let key = descriptor.label_key();
        if !verbatim_i18n::loader().has(key) {
            log::warning!(
                Category::Synthesizers,
                setting = %descriptor.id(),
                key,
                "a synthesizer's setting names no label message; it is shown by its id"
            );
        }
    }
    let values = values(running);
    let controls = controls(running);
    controls
        .map(|control| Held::new(&control, &[], &values))
        .collect()
}

/// Has `held` show what `running` has, once the changes up to `answered` are: whether
/// they were made anew, since another synthesizer runs.
pub(super) fn show(
    held: &mut Vec<Held<Tried>>,
    running: &RunningSynth,
    answered: Option<ChangeNumber>,
) -> bool {
    if !controls(running).eq(held.iter().map(|held| held.control.clone())) {
        *held = of(running);
        return true;
    }
    let values = values(running);
    for held in held {
        held.show(&values);
        held.settle(answered);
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

    /// The user moved its widget to `position`: the change to try, numbered by
    /// `number`; none while a try of that value is waited for, as at the end of a slider
    /// an arrow is held at. A value that was answered is tried again, since the ring
    /// may have changed it, of which the dialog is not told.
    pub(super) fn tries(
        &mut self,
        position: i32,
        number: impl FnOnce() -> ChangeNumber,
    ) -> Option<(ChangeNumber, Change)> {
        let value = self.value_at(position)?;
        if self
            .change
            .as_ref()
            .is_some_and(|tried| tried.value == value)
        {
            return None;
        }
        let number = number();
        self.change = Some(Tried {
            number,
            value: value.clone(),
        });
        let setting = self.control.setting.clone();
        Some((number, Change { setting, value }))
    }
}
