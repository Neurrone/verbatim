//! A setting at a value, as a `setting` field and a step `until saved` name it.

use std::fmt;

use serde_json::Value;
use verbatim_settings::{Settings, nvda};

use crate::text;

/// A setting of the settings file and a value of its kind: the path of its key,
/// its tables' names before it with dots between, then the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    path: String,
    value: Value,
}

impl Saved {
    /// Reads `text`, `speech.synth_settings.espeak.rate 95`: the value is a
    /// number, `true` or `false`, or else text.
    ///
    /// # Errors
    ///
    /// Returns an error where the settings have no such setting, or the value
    /// is not of its kind.
    pub(super) fn parse(text: &str) -> Result<Self, String> {
        let (path, value) = text
            .split_once(' ')
            .ok_or_else(|| format!("{text:?} is not a setting and its value"))?;
        // What is no JSON is text, as is JSON of any other kind.
        let bare = serde_json::from_str::<Value>(value).ok();
        let value = match bare.filter(|bare| bare.is_boolean() || bare.is_number()) {
            Some(bare) => bare,
            None => Value::String(text::read(value)?),
        };
        let saved = Self {
            path: path.to_owned(),
            value,
        };
        let settings = saved.set_in(&Settings::default())?;
        match saved.found(&settings) {
            Some(value) if value == saved.value => Ok(saved),
            Some(value) => Err(format!("{path} takes {} as {value}", saved.value)),
            None => Err(format!("{path} is no setting of the settings file")),
        }
    }

    /// The path of its key.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The same as NVDA's own: its setting's sections and key, with dots
    /// between, and the value.
    ///
    /// # Errors
    ///
    /// Returns an error where NVDA has none like it ([`nvda::given`]).
    pub fn nvda(&self) -> Result<(String, String), String> {
        let value = match self.value.as_str() {
            Some(text) => text.to_owned(),
            None => self.value.to_string(),
        };
        nvda::given(&self.path, &value)
    }

    /// `settings` but for this one, as the settings' types read it: a name they
    /// do not have is left out.
    ///
    /// # Errors
    ///
    /// Returns an error where the value is not of the setting's kind.
    pub fn set_in(&self, settings: &Settings) -> Result<Settings, String> {
        let wrong = |error: &dyn fmt::Display| format!("{self}: {error}");
        let mut all = serde_json::to_value(settings).map_err(|error| wrong(&error))?;
        let mut at = &mut all;
        for name in self.path.split('.') {
            if at.is_null() {
                *at = Value::Object(serde_json::Map::new());
            }
            let table = at
                .as_object_mut()
                .ok_or_else(|| wrong(&format_args!("{name} is in no table")))?;
            at = table.entry(name).or_insert(Value::Null);
        }
        at.clone_from(&self.value);
        serde_json::from_value(all).map_err(|error| wrong(&error))
    }

    /// The value it is to have.
    #[must_use]
    pub const fn value(&self) -> &Value {
        &self.value
    }

    /// The value `settings` have for it, none where they have no such setting.
    #[must_use]
    pub fn found(&self, settings: &Settings) -> Option<Value> {
        let mut at = serde_json::to_value(settings).ok()?;
        for name in self.path.split('.') {
            at = at.get_mut(name)?.take();
        }
        Some(at)
    }
}

impl fmt::Display for Saved {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = match self.value.as_str() {
            // Text that reads as another value is quoted.
            Some(value) if serde_json::from_str::<Value>(value).is_ok() => text::quote(value),
            Some(value) => text::write(value),
            None => self.value.to_string(),
        };
        write!(formatter, "{} {value}", self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A setting is known by the settings' own types, its value too.
    #[test]
    fn a_setting_and_its_value_are_the_settings_own() {
        for text in [
            "speech.synth_settings.espeak.rate 95",
            "speech.synth_settings.espeak.variant max",
            "speech.synth_settings.espeak.variant \"95\"",
            "speech.trim_leading_silence false",
            "speech.synthesizer onecore",
            "keyboard.layout laptop",
            "audio.sound_volume 40",
            "theme.id default",
        ] {
            let saved = Saved::parse(text).expect(text);
            assert_eq!(saved.to_string(), text);
        }
        for text in [
            "speech.synth_settings.espeak.rate",
            "speech.rate 95",
            "speech 95",
            "speech.synth_settings.espeak 95",
            "speech.trim_leading_silence maybe",
            "speech.trim_leading_silence.on true",
            "keyboard.layout dvorak",
            "audio.sound_volume loud",
        ] {
            assert!(Saved::parse(text).is_err(), "{text}");
        }
    }

    /// Settings are read by value, and one a map lacks is none.
    #[test]
    fn a_value_is_found_in_settings() {
        let rate = Saved::parse("speech.synth_settings.espeak.rate 95").expect("a rate");
        assert_eq!(rate.found(&Settings::default()), None);
        let settings = rate.set_in(&Settings::default()).expect("settings");
        assert_eq!(rate.found(&settings), Some(Value::from(95)));
        let trims = Saved::parse("speech.trim_leading_silence false").expect("a switch");
        assert_eq!(trims.found(&settings), Some(Value::Bool(true)));
        let both = trims.set_in(&settings).expect("settings");
        assert_eq!(rate.found(&both), Some(Value::from(95)));
        assert_eq!(trims.found(&both), Some(Value::Bool(false)));
    }
}
