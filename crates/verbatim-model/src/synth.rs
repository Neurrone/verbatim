//! Data-driven synthesizer settings, mirroring NVDA's driver-setting model
//! (`nvda/source/autoSettingsUtils/driverSetting.py` 15 to 152,
//! `DriverSetting` and its kinds; `nvda/source/gui/settingsDialogs.py` 1546 to 1576,
//! `AutoSettingsMixin.updateDriverSettings`) so the settings GUI
//! generates its controls from them and future synths get controls
//! for free. Beside them is what Core and the speech reducer tell each other of
//! synthesizers: Core's settings of them, those it asks for, the one that
//! runs, and one that did not start.

use serde::{Deserialize, Serialize};

use crate::ShownValue;

/// The ids of the synthesizers Verbatim has: a synthesizer host runs each.
pub mod ids {
    /// Windows `OneCore` voices.
    pub const ONECORE: &str = "onecore";

    /// eSpeak NG.
    pub const ESPEAK: &str = "espeak";

    /// Each of them, in the order they are tried where the user chose none.
    pub const ALL: [&str; 2] = [ESPEAK, ONECORE];

    /// The message that names the synthesizer `id`; none for one Verbatim does
    /// not have, which is called by its id.
    #[must_use]
    pub fn message(id: &str) -> Option<&'static str> {
        match id {
            ONECORE => Some("synth-name-onecore"),
            ESPEAK => Some("synth-name-espeak"),
            _ => None,
        }
    }
}

/// Stable identifier of a synthesizer, used in config and the synth list.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SynthId(pub String);

impl SynthId {
    /// Wraps an identifier string such as `onecore`.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

impl std::fmt::Display for SynthId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Stable identifier of one driver setting, such as `rate` or `voice`.
///
/// The conventional ids — `voice`, `variant`, `rate`, `rate-boost`, `pitch`,
/// `inflection`, `volume` — match NVDA's factory settings so persisted
/// values stay portable across drivers.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SettingId(pub String);

impl SettingId {
    /// Wraps an identifier string such as `rate`.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

impl std::fmt::Display for SettingId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The value of one driver setting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingValue {
    /// Value of a [`Setting::Number`] setting.
    Number(i32),
    /// Selected option id of a [`Setting::Choice`] setting.
    Choice(String),
    /// Value of a [`Setting::Toggle`] setting.
    Toggle(bool),
}

/// One setting of a synthesizer with its value, from which the GUI makes its
/// control. The value is always one it can have: the constructors and
/// [`Setting::holding`] make sure of it, one that another process sends is
/// checked as it is read, and the ring's steps keep to its bounds.
///
/// `label_key` fields are Fluent message ids resolved through
/// `verbatim-i18n`, never display text: the localization rule applies to
/// a synthesizer's settings too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub enum Setting {
    /// A number, shown as a slider. NVDA convention: 0 to 100
    /// with small step 1, normal step 5, large step 10.
    Number {
        /// Which setting.
        id: SettingId,
        /// The message that labels its control.
        label_key: String,
        /// Its lowest value.
        min: i32,
        /// Its highest value.
        max: i32,
        /// NVDA's `minStep`, by which a slider moves at the least.
        small_step: i32,
        /// NVDA's `normalStep`, by which the ring moves.
        normal_step: i32,
        /// NVDA's `largeStep`, a slider's page step, twice which the ring's
        /// larger step moves.
        large_step: i32,
        /// Its value.
        value: i32,
    },
    /// One of a list, shown as a combo box: a voice or a variant.
    Choice {
        /// Which setting.
        id: SettingId,
        /// The message that labels its control.
        label_key: String,
        /// Each option's id with its display name, in display order. The names
        /// come from the driver (voice names) and are not localized further.
        options: Vec<(String, String)>,
        /// The place of its value among them.
        at: usize,
    },
    /// On or off, shown as a check box: rate boost.
    Toggle {
        /// Which setting.
        id: SettingId,
        /// The message that labels its control.
        label_key: String,
        /// Its value.
        on: bool,
    },
}

impl Serialize for Setting {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Setting {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let setting = Self::deserialize(deserializer)?;
        let has = match &setting {
            Self::Number {
                min, max, value, ..
            } => (*min..=*max).contains(value),
            Self::Choice { options, at, .. } => *at < options.len(),
            Self::Toggle { .. } => true,
        };
        if has {
            Ok(setting)
        } else {
            let id = setting.which();
            let why = format!("the setting {id} is at a value it cannot have");
            Err(serde::de::Error::custom(why))
        }
    }
}

impl Setting {
    /// A number with NVDA's standard range, 0 to 100, and steps, at `value`,
    /// which is in that range.
    #[must_use]
    pub fn standard_number(
        id: impl Into<String>,
        label_key: impl Into<String>,
        value: i32,
    ) -> Self {
        Self::Number {
            id: SettingId::new(id),
            label_key: label_key.into(),
            min: 0,
            max: 100,
            small_step: 1,
            normal_step: 5,
            large_step: 10,
            value,
        }
    }

    /// The one of `options` whose id is `value`; none where there is none, so a
    /// driver whose voice is not in its list has no voice setting. A limit: NVDA
    /// shows one with nothing chosen. No synthesizer of today's has such a voice.
    #[must_use]
    pub fn choice(
        id: impl Into<String>,
        label_key: impl Into<String>,
        options: Vec<(String, String)>,
        value: &str,
    ) -> Option<Self> {
        let at = options.iter().position(|(option, _)| option == value)?;
        Some(Self::Choice {
            id: SettingId::new(id),
            label_key: label_key.into(),
            options,
            at,
        })
    }

    /// It at `asked` instead.
    ///
    /// # Errors
    ///
    /// Why it cannot have that value.
    pub fn holding(mut self, asked: &SettingValue) -> Result<Self, String> {
        match (&mut self, asked) {
            (
                Self::Number {
                    id,
                    min,
                    max,
                    value,
                    ..
                },
                SettingValue::Number(asked),
            ) => {
                if !(*min..=*max).contains(asked) {
                    return Err(format!("setting {id} value {asked} outside {min}..={max}"));
                }
                *value = *asked;
            }
            (
                Self::Choice {
                    id, options, at, ..
                },
                SettingValue::Choice(asked),
            ) => {
                let place = options.iter().position(|(option, _)| option == asked);
                *at = place.ok_or_else(|| format!("setting {id} has no option {asked}"))?;
            }
            (Self::Toggle { on, .. }, SettingValue::Toggle(asked)) => *on = *asked,
            (Self::Number { id, .. } | Self::Choice { id, .. } | Self::Toggle { id, .. }, _) => {
                return Err(format!("setting {id} value has the wrong type"));
            }
        }
        Ok(self)
    }

    /// Which setting it is.
    #[must_use]
    pub const fn which(&self) -> &SettingId {
        match self {
            Self::Number { id, .. } | Self::Choice { id, .. } | Self::Toggle { id, .. } => id,
        }
    }

    /// The message that labels its control.
    #[must_use]
    pub fn label_key(&self) -> &str {
        match self {
            Self::Number { label_key, .. }
            | Self::Choice { label_key, .. }
            | Self::Toggle { label_key, .. } => label_key,
        }
    }

    /// Its value.
    #[must_use]
    #[expect(clippy::indexing_slicing, reason = "a place is always in its list")]
    pub fn value(&self) -> SettingValue {
        match self {
            Self::Number { value, .. } => SettingValue::Number(*value),
            Self::Choice { options, at, .. } => SettingValue::Choice(options[*at].0.clone()),
            Self::Toggle { on, .. } => SettingValue::Toggle(*on),
        }
    }

    /// Its value as it is said: NVDA's `_getReportValue`.
    #[must_use]
    #[expect(clippy::indexing_slicing, reason = "a place is always in its list")]
    pub fn shown(&self) -> ShownValue {
        match self {
            Self::Number { value, .. } => ShownValue::Number(*value),
            Self::Choice { options, at, .. } => ShownValue::Named(options[*at].1.clone()),
            Self::Toggle { on, .. } => ShownValue::Switch(*on),
        }
    }
}

/// Values by their settings' ids: those asked for, and those a host tells after
/// a change, which leave out the lists of voices.
pub type Values = Vec<(SettingId, SettingValue)>;

/// The value of each of `settings`.
#[must_use]
pub fn values_of(settings: &[Setting]) -> Values {
    let value = |setting: &Setting| (setting.which().clone(), setting.value());
    settings.iter().map(value).collect()
}

/// A synthesizer to try, with the settings to give it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    /// The synthesizer.
    pub synthesizer: SynthId,
    /// Every value Core has for it. A setting not named is to have the
    /// synthesizer's own value, and one it does not have is ignored.
    pub settings: Values,
}

/// What Core wants speech to run, whole: the one form of request for a start, a
/// change of a setting, a change of synthesizer, and later the profiles
/// (Dickson, 2026-12-27). Speech finds what differs from what it runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SynthRequest {
    /// The synthesizer to run.
    pub first: Wanted,
    /// Those to try after it, in order, used only where speech has to start
    /// one.
    pub fallbacks: Vec<Wanted>,
    /// What holds whichever of them runs.
    #[serde(flatten)]
    pub whole: WholeSpeech,
}

/// What the user's settings say of all speech, whatever the synthesizer. Core
/// sends it and speech holds it whole, so that a setting added here is named
/// only where the file's section gives it and where speech uses it. It has no
/// default, so that a setting left out does not pass unnoticed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WholeSpeech {
    /// Whether the silence a part's audio starts with is left out, from the next
    /// part asked for on.
    pub trim_leading_silence: bool,
}

/// A synthesizer as it runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningSynth {
    /// The synthesizer.
    pub synthesizer: SynthId,
    /// Its settings, in display order.
    pub settings: Vec<Setting>,
}

/// Why a synthesizer did not start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unstarted {
    /// The synthesizer.
    pub synthesizer: SynthId,
    /// What it was doing.
    pub step: String,
    /// What went wrong.
    pub why: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A setting another process sends at a value it cannot have is refused as it is
    /// read, so that no reader of its place among the options meets one past them.
    #[test]
    fn a_setting_at_a_value_it_cannot_have_is_not_read() {
        let options = vec![("anna".to_owned(), "Anna".to_owned())];
        let voice = Setting::choice("voice", "setting-voice", options, "anna").unwrap();
        let rate = Setting::standard_number("rate", "setting-rate", 50);
        for (setting, good, bad) in [
            (voice, "\"at\":0", "\"at\":1"),
            (rate, "\"value\":50", "\"value\":101"),
        ] {
            let sent = serde_json::to_string(&setting).unwrap();
            assert_eq!(serde_json::from_str::<Setting>(&sent).unwrap(), setting);
            let bad = sent.replace(good, bad);
            assert_ne!(bad, sent);
            let why = serde_json::from_str::<Setting>(&bad)
                .unwrap_err()
                .to_string();
            assert!(why.contains("a value it cannot have"), "{why}");
        }
    }
}
