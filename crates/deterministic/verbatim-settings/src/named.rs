//! The one place where a setting's name finds its key in the settings file, and
//! the judge of a new value for it.

use serde::Deserialize;
use serde_json::{Map, Value};
use verbatim_log::LevelSetting;
use verbatim_model::synth::{SettingId, SynthId};

use crate::dialog::{Change, Owner, Problem, SettingAt};
use crate::nvda::{Against, MANY, settings};
use crate::pages::{Page, windows};
use crate::{ConfigValue, KeysChoice, Settings};

/// The key of the synthesizers' own settings, whose names go on from it.
const OF_SYNTHESIZERS: &str = "speech.synth_settings";

/// The key a name names.
#[derive(Clone, Debug)]
pub(crate) struct Place<'a> {
    /// The key as [`settings`] has it.
    key: String,
    /// How it stands to NVDA's.
    pub(crate) against: Against,
    /// The synthesizer it is of, where the key stands for one of each.
    pub(crate) many: Option<&'a str>,
}

impl<'a> Place<'a> {
    /// The key `name` names. A synthesizer's id is all that stands between the
    /// key's known start and end, whatever is in it.
    pub(crate) fn of(name: &'a str) -> Option<Self> {
        settings().into_iter().find_map(|(key, against)| {
            let many = match key.split_once(MANY) {
                None if name == key => None,
                None => return None,
                Some((start, end)) => {
                    let many = name.strip_prefix(start)?.strip_suffix(end)?;
                    Some(Some(many).filter(|many| !many.is_empty())?)
                }
            };
            Some(Self { key, against, many })
        })
    }

    /// The sections it is in, then its own name.
    fn path(&self) -> impl Iterator<Item = &str> {
        let part = |part| match self.many {
            Some(many) if part == MANY => many,
            Some(_) | None => part,
        };
        self.key.split('.').map(part)
    }

    /// Its value in the file's `tree`.
    fn read<'tree>(&self, tree: &'tree Value) -> Option<&'tree Value> {
        self.path().try_fold(tree, |at, part| at.get(part))
    }

    /// `tree` with `value` there; none where what should be a section is none.
    fn write(&self, mut tree: Value, value: Value) -> Option<Value> {
        let place = self.path().try_fold(&mut tree, |at, part| {
            // A synthesizer may have no section yet.
            if at.is_null() {
                *at = Value::Object(Map::new());
            }
            Some(at.as_object_mut()?.entry(part).or_insert(Value::Null))
        });
        *place? = value;
        Some(tree)
    }
}

/// Who judges a change of a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Judge {
    /// [`Settings::with`], by the settings file's own type.
    File,
    /// The synthesizer that runs, whose own setting it is.
    Synthesizer,
}

impl SettingAt {
    /// Verbatim's own setting `name`.
    #[must_use]
    pub fn own(name: impl Into<String>) -> Self {
        Self {
            owner: Owner::Verbatim,
            name: name.into(),
        }
    }

    /// The setting that is the synthesizer in use.
    #[must_use]
    pub fn synthesizer() -> Self {
        Self::own("speech.synthesizer")
    }

    /// The setting that is the audio device in use.
    #[must_use]
    pub fn output_device() -> Self {
        Self::own("audio.output_device")
    }

    /// Whether the audio thread is asked for a change of it: one of the two that are
    /// the [`OutputChoice`](verbatim_model::OutputChoice).
    #[must_use]
    pub fn is_of_output(&self) -> bool {
        *self == Self::output_device() || *self == Self::own("audio.skip_audio_effects")
    }

    /// The setting `id` of `synthesizer`'s own, which [`among`](Self::among) finds.
    #[must_use]
    pub fn of_synthesizer(synthesizer: &SynthId, id: &SettingId) -> Self {
        Self::own(format!("{OF_SYNTHESIZERS}.{synthesizer}.{id}"))
    }

    /// Whether the settings file has a value of it for each synthesizer.
    #[must_use]
    pub fn is_of_each_synthesizer(&self) -> bool {
        self.owner == Owner::Verbatim && self.place().is_some_and(|place| place.many.is_some())
    }

    /// The same setting of `synthesizer`, where it is one the settings file has for
    /// each of them; none for any other.
    #[must_use]
    pub fn moved_to(&self, SynthId(synthesizer): &SynthId) -> Option<Self> {
        let place = self.place().filter(|_| self.is_of_each_synthesizer())?;
        Some(Self::own(place.key.replace(MANY, synthesizer)))
    }

    /// Its name among the settings of `synthesizer`; none where it is not one of
    /// that synthesizer's own.
    #[must_use]
    pub fn among(&self, SynthId(synthesizer): &SynthId) -> Option<&str> {
        if self.judge() != Some(Judge::Synthesizer) {
            return None;
        }
        let own = self.name.strip_prefix(OF_SYNTHESIZERS)?.strip_prefix('.')?;
        own.strip_prefix(synthesizer.as_str())?.strip_prefix('.')
    }

    /// Who judges a change of it; none where there is no such setting.
    #[must_use]
    pub fn judge(&self) -> Option<Judge> {
        // No extension has a setting before its host runs any.
        if self.owner != Owner::Verbatim {
            return None;
        }
        let of_one = self.name.strip_prefix(OF_SYNTHESIZERS);
        if of_one.is_some_and(|rest| rest.starts_with('.')) {
            return Some(Judge::Synthesizer);
        }
        self.place().map(|_| Judge::File)
    }

    fn place(&self) -> Option<Place<'_>> {
        Place::of(&self.name)
    }
}

impl From<ConfigValue> for Value {
    fn from(value: ConfigValue) -> Self {
        match value {
            ConfigValue::Flag(flag) => Self::from(flag),
            ConfigValue::Integer(number) => Self::from(number),
            ConfigValue::Text(text) => Self::from(text),
        }
    }
}

impl Settings {
    /// The file's keys with their values.
    #[expect(
        clippy::expect_used,
        reason = "each key of the file's type is text, and none of its values can refuse to be written"
    )]
    fn tree(&self) -> Value {
        serde_json::to_value(self).expect("the settings have a written form")
    }

    /// The settings with all of `changes`, judged by the type of each and by the
    /// rules a read of the file has.
    ///
    /// # Errors
    ///
    /// The problem of each change that cannot be taken, and there is at least one:
    /// none of the changes is then taken. A synthesizer's own setting is refused,
    /// since only the synthesizer knows what it can have ([`SettingAt::judge`]).
    pub fn with(&self, changes: &[Change]) -> Result<Self, Vec<Problem>> {
        let mut problems = Vec::new();
        let mut placed = Vec::new();
        let (mut tree, mut settings) = (self.tree(), self.clone());
        for Change { setting, value } in changes {
            let Some(judge) = setting.judge() else {
                problems.push(Problem::NoSuchSetting(setting.clone()));
                continue;
            };
            let place = setting.place().filter(|_| judge == Judge::File);
            let value = Value::from(value.clone());
            // One after another, so that a value the type refuses is told from
            // the rest.
            let read = place.and_then(|place| {
                let changed = place.write(tree.clone(), value.clone())?;
                let read = Self::deserialize(&changed).ok()?;
                Some((read, changed, place))
            });
            match read {
                Some((read, changed, place)) => {
                    (settings, tree) = (read, changed);
                    placed.push((setting, place, value));
                }
                None => problems.push(Problem::NotAllowed(setting.clone())),
            }
        }
        // What the read did not take as it was given, with every change in, since
        // the Verbatim keys are judged together.
        let now = settings.tree();
        let beyond = settings.out_of_range();
        for (setting, place, value) in placed {
            let beyond = beyond.iter().any(|number| number.setting == setting.name);
            let unknown = place.key == "log_level"
                && matches!(settings.global.log_level, LevelSetting::Unknown(_));
            if beyond || unknown || place.read(&now) != Some(&value) {
                problems.push(Problem::NotAllowed(setting.clone()));
            }
        }
        if problems.is_empty() {
            Ok(settings)
        } else {
            Err(problems)
        }
    }

    /// The value [in use](Self::in_use) of each setting that has a control in one of
    /// the [`windows`], and of no other: a setting is shown by getting its control.
    #[must_use]
    pub fn shown(&self, synthesizer: &str) -> Vec<(SettingAt, ConfigValue)> {
        let windows = windows(&SynthId::new(synthesizer));
        let mut shown = self.in_use(synthesizer);
        shown.retain(|(setting, _)| {
            let mut controls = windows.iter().flat_map(Page::controls);
            controls.any(|control| control.setting == *setting)
        });
        shown
    }

    /// The value of each setting that [`with`](Self::with) takes, as whatever reads
    /// the settings file takes it, while the synthesizer in use is `synthesizer`: of
    /// what every synthesizer has, that
    /// one's; of a number beyond its setting's range, the nearer end; and the
    /// Verbatim keys though the file leaves them to the layout. A setting that
    /// neither the file nor a rule gives a value is left out. One that is read only
    /// as Verbatim starts may differ from what runs.
    fn in_use(&self, synthesizer: &str) -> Vec<(SettingAt, ConfigValue)> {
        let mut used = self.clone();
        if let LevelSetting::Unknown(_) = used.global.log_level {
            used.global.log_level = LevelSetting::default();
        }
        used.per_profile.speech.synthesizer = Some(synthesizer.to_owned());
        let spelling = self.per_profile.speech.spelling_of(synthesizer);
        let sections = &mut used.per_profile.speech.spelling;
        sections.insert(synthesizer.to_owned(), spelling);
        let keys = self
            .per_profile
            .verbatim_keys
            .keys
            .in_layout(self.per_profile.keyboard.layout);
        used.per_profile.verbatim_keys.keys = KeysChoice::Chosen(keys);
        let (tree, beyond) = (used.tree(), used.out_of_range());
        let settings = settings().into_iter();
        let settings = settings.filter(|(key, _)| *key != OF_SYNTHESIZERS);
        let in_use = settings.filter_map(|(key, against)| {
            let name = key.replace(MANY, synthesizer);
            let many = key.contains(MANY).then_some(synthesizer);
            let value = Place { key, against, many }.read(&tree)?;
            let end = beyond.iter().find(|number| number.setting == name);
            let value = match end {
                Some(number) => ConfigValue::Integer(number.used.into()),
                // Nothing else in the tree but a key left out is no such value.
                None => ConfigValue::deserialize(value).ok()?,
            };
            Some((SettingAt::own(name), value))
        });
        in_use.collect()
    }
}

#[cfg(test)]
mod tests;
