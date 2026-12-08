//! Data-driven synthesizer settings, mirroring NVDA's driver-setting model
//! (`docs/nvda/gui-and-settings.md`, "Driver settings: GUI from
//! descriptors") so the settings GUI
//! generates its controls from descriptors and future synths get controls
//! for free.

use serde::{Deserialize, Serialize};

/// Stable identifier of a synthesizer, used in config and the synth list.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

/// One entry in the synthesizer list: id plus display name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SynthChoice {
    /// Stable identifier.
    pub id: SynthId,
    /// Human-readable name shown in the Select Synthesizer dialog.
    pub display_name: String,
}

/// Stable identifier of one driver setting, such as `rate` or `voice`.
///
/// The conventional ids — `voice`, `variant`, `rate`, `rate-boost`, `pitch`,
/// `inflection`, `volume` — match NVDA's factory settings so persisted
/// values stay portable across drivers.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
    /// Value of a [`SettingDescriptor::Numeric`] setting.
    Number(i32),
    /// Selected option id of a [`SettingDescriptor::Choice`] setting.
    Choice(String),
    /// Value of a [`SettingDescriptor::Toggle`] setting.
    Toggle(bool),
}

/// Describes one driver setting so the GUI can generate a control for it.
///
/// `label_key` fields are Fluent message ids resolved through
/// `verbatim-i18n`, never display text — the localization rule applies to
/// descriptors too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingDescriptor {
    /// A numeric setting rendered as a slider. NVDA convention: 0 to 100
    /// with small step 1, normal step 5, large step 10.
    Numeric {
        /// Stable setting id.
        id: SettingId,
        /// Fluent message id of the control label.
        label_key: String,
        /// Smallest value.
        min: i32,
        /// Largest value.
        max: i32,
        /// Arrow-key step.
        small_step: i32,
        /// Step used by the future settings ring.
        normal_step: i32,
        /// Page-up and page-down step.
        large_step: i32,
    },
    /// A string setting with enumerated options, rendered as a combo box —
    /// voice and variant.
    Choice {
        /// Stable setting id.
        id: SettingId,
        /// Fluent message id of the control label.
        label_key: String,
        /// Option pairs of stable option id and display name, in display
        /// order. Option display names come from the driver (voice names)
        /// and are not localized further.
        options: Vec<(String, String)>,
    },
    /// A boolean setting rendered as a check box — rate boost.
    Toggle {
        /// Stable setting id.
        id: SettingId,
        /// Fluent message id of the control label.
        label_key: String,
    },
}

impl SettingDescriptor {
    /// A numeric descriptor with the NVDA-standard 0 to 100 range and steps.
    #[must_use]
    pub fn standard_numeric(id: impl Into<String>, label_key: impl Into<String>) -> Self {
        Self::Numeric {
            id: SettingId::new(id),
            label_key: label_key.into(),
            min: 0,
            max: 100,
            small_step: 1,
            normal_step: 5,
            large_step: 10,
        }
    }

    /// The setting's stable id.
    #[must_use]
    pub fn id(&self) -> &SettingId {
        match self {
            Self::Numeric { id, .. } | Self::Choice { id, .. } | Self::Toggle { id, .. } => id,
        }
    }

    /// The Fluent message id of the control label.
    #[must_use]
    pub fn label_key(&self) -> &str {
        match self {
            Self::Numeric { label_key, .. }
            | Self::Choice { label_key, .. }
            | Self::Toggle { label_key, .. } => label_key,
        }
    }
}

/// A driver's setting as the settings dialog shows it: its descriptor, and
/// its label parsed once from the descriptor's `label_key`, a value from
/// the driver, where the speech manager takes the driver's settings.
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
        let label = match LabelKey::parse(descriptor.label_key()) {
            Some(key) => SettingLabel::Message(key),
            None => {
                tracing::warn!(
                    target: "verbatim::speech",
                    setting = %descriptor.id(),
                    key = descriptor.label_key(),
                    "a synthesizer's setting names no label message; it is shown by its id"
                );
                SettingLabel::Unlabelled
            }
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
            SettingLabel::Message(key) => key.text(),
            SettingLabel::Unlabelled => self.descriptor.id().to_string(),
        }
    }
}

/// A setting's label, parsed from the driver's `label_key`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingLabel {
    /// The key names a message.
    Message(LabelKey),
    /// The key is empty or names no message: the setting is shown by its
    /// id, which its [`Setting`]'s descriptor holds.
    Unlabelled,
}

/// A label key that names a message of Verbatim's own: its only
/// constructor checks that the message exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelKey(String);

impl LabelKey {
    /// `key`, when it names a message.
    fn parse(key: &str) -> Option<Self> {
        verbatim_i18n::loader()
            .has(key)
            .then(|| Self(key.to_owned()))
    }

    /// The message's text.
    #[must_use]
    pub fn text(&self) -> String {
        verbatim_i18n::loader().get(&self.0)
    }
}

#[cfg(test)]
mod tests {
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
        assert_eq!(
            labelled.label(),
            &SettingLabel::Message(LabelKey("setting-rate-boost".to_owned()))
        );
        assert_eq!(labelled.label_text(), "Rate boos&t");
        for key in ["", "no-such-message"] {
            let unlabelled = toggle(key);
            assert_eq!(unlabelled.label(), &SettingLabel::Unlabelled, "{key:?}");
            assert_eq!(unlabelled.label_text(), "rate-boost", "{key:?}");
        }
    }

    #[test]
    fn standard_numeric_uses_nvda_range_and_steps() {
        assert_eq!(
            SettingDescriptor::standard_numeric("rate", "setting-rate"),
            SettingDescriptor::Numeric {
                id: SettingId::new("rate"),
                label_key: "setting-rate".to_owned(),
                min: 0,
                max: 100,
                small_step: 1,
                normal_step: 5,
                large_step: 10,
            }
        );
    }

    #[test]
    fn descriptor_accessors_reach_every_variant() {
        let descriptors = [
            SettingDescriptor::standard_numeric("rate", "setting-rate"),
            SettingDescriptor::Choice {
                id: SettingId::new("voice"),
                label_key: "setting-voice".into(),
                options: vec![("one".into(), "One".into())],
            },
            SettingDescriptor::Toggle {
                id: SettingId::new("rate-boost"),
                label_key: "setting-rate-boost".into(),
            },
        ];
        let reached: Vec<(&str, &str)> = descriptors
            .iter()
            .map(|descriptor| (descriptor.id().0.as_str(), descriptor.label_key()))
            .collect();
        assert_eq!(
            reached,
            [
                ("rate", "setting-rate"),
                ("voice", "setting-voice"),
                ("rate-boost", "setting-rate-boost"),
            ]
        );
    }
}
