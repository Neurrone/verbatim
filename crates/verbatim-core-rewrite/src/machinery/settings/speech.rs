//! The running synthesizer's settings: what speech last answered, what is
//! asked of it and not yet answered, and the save of what was taken.
//!
//! The two are apart because one is in effect and the other in flight. A value
//! asked is saved only once speech has answered that it runs as asked, the last
//! step's or an earlier one's that the last did not replace after all. One
//! refused, clamped or dropped is logged; where what runs was never asked for,
//! the file keeps what the user had, as it does for any other value that changed
//! unasked, such as one a restart dropped.

use std::collections::BTreeMap;

use verbatim_model::synth::{RunningSynth, SettingDescriptor, SettingId, SettingValue, SynthId};
use verbatim_model::{ShownValue, TraceId};
use verbatim_protocol::peer::RequestNumber;
use verbatim_protocol::speech::SpeechAsk;
use verbatim_settings::dialog::{PageId, ToDialog};
use verbatim_settings::{ConfigValue, Rendering, SoundVolume, SpellingConfig};

use super::{Settings, Wrote};
use crate::machinery::commands::Pressed;
use crate::machinery::cx::Cx;
use crate::machinery::queue::{Entry, Running};
use crate::machinery::reducer::{Decision, Effect, Lifetime, Shared};
use crate::machinery::started::About;

/// Speech's synthesizer, as Core knows it.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum SpeechSettings {
    /// Core's first request is out: nothing has run yet.
    Starting {
        /// Its number.
        request: RequestNumber,
        /// The page of the settings dialog last asked for meanwhile, which shows
        /// once a synthesizer runs, so that no window opens without its controls.
        open: Option<PageId>,
    },
    /// A synthesizer runs.
    Runs(Runs),
}

/// The synthesizer that runs.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Runs {
    synthesizer: SynthId,
    /// Its settings as speech last answered, in its own order.
    answered: Vec<RingSetting>,
    /// What is asked and not answered.
    asked: Option<Asked>,
}

/// What Core has asked since speech's last answer, which only the answer to
/// the newest request ends.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Asked {
    request: RequestNumber,
    /// Each setting asked for and not answered, by this request and those it
    /// replaced. This one names them all, so its answer tells what became of
    /// each. It is never empty.
    steps: BTreeMap<SettingId, Steps>,
}

/// The values asked of one setting since the last answer Core took. Each is
/// here once, so there are never more than the setting can have, however long
/// a key is held.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Steps {
    /// Those a newer step replaced, in no order that counts. Speech goes back
    /// to one of them where a host ran it and the newest is refused.
    replaced: Vec<SettingValue>,
    /// The one wanted, never among the replaced.
    pub(super) newest: SettingValue,
}

impl Steps {
    const fn first(value: SettingValue) -> Self {
        Self {
            replaced: Vec::new(),
            newest: value,
        }
    }

    /// `value` is asked in place of the newest.
    fn step(&mut self, value: SettingValue) {
        self.replaced.retain(|earlier| *earlier != value);
        let before = std::mem::replace(&mut self.newest, value);
        if before != self.newest {
            self.replaced.push(before);
        }
    }

    /// Whether the user asked for `value`.
    fn asked(&self, value: &SettingValue) -> bool {
        self.newest == *value || self.replaced.contains(value)
    }
}

/// One setting of the running synthesizer with its value, which is always one
/// it can take: only [`RingSetting::of`] makes one, and what gives it another
/// value, [`RingSetting::holding`] and the ring's steps, keeps to its bounds.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RingSetting {
    /// A number.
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
        step: i32,
        /// NVDA's `largeStep`, twice which the ring's larger step moves.
        large_step: i32,
        /// Its value.
        value: i32,
    },
    /// One of a list.
    Choice {
        /// Which setting.
        id: SettingId,
        /// The message that labels its control.
        label_key: String,
        /// Each option's id with its display name.
        options: Vec<(String, String)>,
        /// The place of its value among them.
        at: usize,
    },
    /// On or off.
    Switch {
        /// Which setting.
        id: SettingId,
        /// The message that labels its control.
        label_key: String,
        /// Its value.
        on: bool,
    },
}

impl RingSetting {
    /// The setting `descriptor` describes, at `value`; none where it cannot
    /// have that value.
    fn of(descriptor: &SettingDescriptor, value: &SettingValue) -> Option<Self> {
        let setting = match descriptor.clone() {
            SettingDescriptor::Numeric {
                id,
                label_key,
                min,
                max,
                small_step,
                normal_step,
                large_step,
            } => Self::Number {
                id,
                label_key,
                min,
                max,
                small_step,
                step: normal_step,
                large_step,
                value: min,
            },
            SettingDescriptor::Choice {
                id,
                label_key,
                options,
            } => Self::Choice {
                id,
                label_key,
                options,
                at: 0,
            },
            SettingDescriptor::Toggle { id, label_key } => Self::Switch {
                id,
                label_key,
                on: false,
            },
        };
        setting.holding(value)
    }

    /// It as speech described it.
    fn descriptor(self) -> SettingDescriptor {
        match self {
            Self::Number {
                id,
                label_key,
                min,
                max,
                small_step,
                step,
                large_step,
                value: _,
            } => SettingDescriptor::Numeric {
                id,
                label_key,
                min,
                max,
                small_step,
                normal_step: step,
                large_step,
            },
            Self::Choice {
                id,
                label_key,
                options,
                at: _,
            } => SettingDescriptor::Choice {
                id,
                label_key,
                options,
            },
            Self::Switch {
                id,
                label_key,
                on: _,
            } => SettingDescriptor::Toggle { id, label_key },
        }
    }

    /// It at `asked` instead; none where it cannot have that value.
    #[must_use]
    pub fn holding(mut self, asked: &SettingValue) -> Option<Self> {
        match (&mut self, asked) {
            (
                Self::Number {
                    min, max, value, ..
                },
                SettingValue::Number(asked),
            ) if (*min..=*max).contains(asked) => *value = *asked,
            (Self::Choice { options, at, .. }, SettingValue::Choice(asked)) => {
                *at = options.iter().position(|(option, _)| option == asked)?;
            }
            (Self::Switch { on, .. }, SettingValue::Toggle(asked)) => *on = *asked,
            _ => return None,
        }
        Some(self)
    }

    /// Which setting it is.
    #[must_use]
    pub const fn which(&self) -> &SettingId {
        match self {
            Self::Number { id, .. } | Self::Choice { id, .. } | Self::Switch { id, .. } => id,
        }
    }

    /// Its value.
    #[must_use]
    #[expect(clippy::indexing_slicing, reason = "a place is always in its list")]
    pub fn value(&self) -> SettingValue {
        match self {
            Self::Number { value, .. } => SettingValue::Number(*value),
            Self::Choice { options, at, .. } => SettingValue::Choice(options[*at].0.clone()),
            Self::Switch { on, .. } => SettingValue::Toggle(*on),
        }
    }

    /// Its value as it is said: NVDA's `_getReportValue`.
    #[must_use]
    #[expect(clippy::indexing_slicing, reason = "a place is always in its list")]
    pub fn shown(&self) -> ShownValue {
        match self {
            Self::Number { value, .. } => ShownValue::Number(*value),
            Self::Choice { options, at, .. } => ShownValue::Named(options[*at].1.clone()),
            Self::Switch { on, .. } => ShownValue::Switch(*on),
        }
    }
}

/// The settings `running` tells, and each it tells no value for that it can
/// have, which is left out.
fn settings_of(running: &RunningSynth) -> (Vec<RingSetting>, Vec<Decision>) {
    let mut settings = Vec::new();
    let mut unusable = Vec::new();
    for descriptor in &running.settings {
        let id = descriptor.id();
        let value = running.values.iter().find(|(of, _)| of == id);
        let value = value.map(|(_, value)| value);
        match value.and_then(|value| RingSetting::of(descriptor, value)) {
            Some(setting) => settings.push(setting),
            None => unusable.push(Decision::UnusableSetting(id.clone(), value.cloned())),
        }
    }
    (settings, unusable)
}

impl SpeechSettings {
    /// Whether a synthesizer runs.
    pub(crate) const fn runs(&self) -> bool {
        matches!(self, Self::Runs(_))
    }
}

/// The setting that is a synthesizer's volume, by the name every synthesizer
/// gives it (NVDA's `VolumeSetting`, `nvda/source/synthDriverHandler.py` 179).
const VOLUME: &str = "volume";

impl Runs {
    fn answered(&self, id: &SettingId) -> Option<&RingSetting> {
        self.answered.iter().find(|setting| setting.which() == id)
    }

    /// `setting` at the value asked of it, if one is.
    fn as_wanted(&self, setting: &RingSetting) -> RingSetting {
        let asked = self.asked.as_ref();
        let asked = asked.and_then(|asked| asked.steps.get(setting.which()));
        let wanted = asked.and_then(|steps| setting.clone().holding(&steps.newest));
        wanted.unwrap_or_else(|| setting.clone())
    }

    /// The synthesizer with its settings, each at the value asked of it.
    pub(super) fn shown(&self) -> RunningSynth {
        let wanted = self.answered.iter().map(|setting| self.as_wanted(setting));
        let described = wanted.map(|setting| {
            let value = (setting.which().clone(), setting.value());
            (setting.descriptor(), value)
        });
        let (settings, values) = described.unzip();
        RunningSynth {
            synthesizer: self.synthesizer.clone(),
            settings,
            values,
        }
    }
}

impl Settings {
    /// Writes `values` into the base's section of `synthesizer`, since no
    /// profile holds speech's values yet.
    // TODO(port): into the profile that was on top (docs/roadmap/profiles.md).
    fn write_speech(
        &mut self,
        synthesizer: &SynthId,
        values: impl IntoIterator<Item = (SettingId, SettingValue)>,
    ) -> Wrote {
        let mut file = self.file().clone();
        for (id, value) in values {
            let sections = &mut file.speech.synth_settings;
            let section = sections.entry(synthesizer.0.clone()).or_default();
            section.insert(id.0, ConfigValue::from(value));
        }
        if file == *self.file() {
            return Wrote::Unchanged;
        }
        self.base.replace_file(file);
        Wrote::Base
    }
}

impl crate::Core {
    /// What the settings say, as they are now, of rendering what is said or
    /// played now: the one maker of a [`Rendering`].
    ///
    /// The exit sound follows no voice, as NVDA's does not: NVDA has ended its
    /// synthesizer by then (`nvda/source/core.py` 1128 and 1138 to 1145).
    pub(in crate::machinery) fn rendering(&self) -> Rendering {
        let file = self.settings.file();
        let voice = match self.reducer.lifetime {
            Lifetime::Running | Lifetime::Quitting(_) => self.voice_volume(),
            Lifetime::Exiting => None,
        };
        Rendering {
            spelling: self.spelling(),
            options: file.theme.options,
            loudness: file.audio.sounds().heard_at(voice),
            // TODO(port): say-all's record answers here once its reading
            // is back (docs/roadmap/text.md).
            say_all: false,
        }
    }

    /// How the running synthesizer says characters: before one runs, the first
    /// listed one, which is the one asked for first.
    fn spelling(&self) -> SpellingConfig {
        let speech = &self.settings.file().speech;
        match &self.reducer.speech_settings {
            SpeechSettings::Starting { .. } => {
                speech.spelling_of(&self.settings.first_synthesizer().0)
            }
            SpeechSettings::Runs(runs) => speech.spelling_of(&runs.synthesizer.0),
        }
    }

    /// The running synthesizer's settings, in its own order, each at the value
    /// last asked of it, or else the one speech last answered; none while no
    /// synthesizer runs yet.
    ///
    /// Core is not told of a value a restart drops, since only a request is
    /// answered. Until the next one is, such a setting is read here at its
    /// older value.
    #[must_use]
    pub fn ring_settings(&self) -> Option<Vec<RingSetting>> {
        match &self.reducer.speech_settings {
            SpeechSettings::Starting { .. } => None,
            SpeechSettings::Runs(runs) => {
                let settings = runs.answered.iter();
                Some(settings.map(|setting| runs.as_wanted(setting)).collect())
            }
        }
    }
}

impl crate::Core {
    /// The running synthesizer's volume, which sounds may follow
    /// (`verbatim_settings::SoundSettings::heard_at`): none while none runs yet,
    /// or where it has no such setting, as NVDA has none then
    /// (`nvda/source/nvwave.py` 461 to 465).
    ///
    /// It is the one last asked, as [`ring_settings`](Self::ring_settings)
    /// gives it, not the one last answered: NVDA's ring sets the synthesizer's
    /// volume at once, and speech gives the host the new value before the words
    /// said after it, so a sound among them is as loud as they are. One that
    /// speech answers it did not take is the answered one again from then.
    ///
    /// One that a restart dropped is not told, so sounds follow the older value
    /// until the next answer.
    pub(crate) fn voice_volume(&self) -> Option<SoundVolume> {
        let SpeechSettings::Runs(runs) = &self.reducer.speech_settings else {
            return None;
        };
        let volume = runs.answered.iter().find(|it| it.which().0 == VOLUME)?;
        match runs.as_wanted(volume) {
            RingSetting::Number { value, .. } => Some(SoundVolume::new(value.into())),
            RingSetting::Choice { .. } | RingSetting::Switch { .. } => None,
        }
    }
}

impl Cx {
    /// Asks speech to give the running synthesizer's setting `id` the value
    /// `value`. It is saved once speech answers that it runs. Said after this,
    /// words are heard with the new value.
    ///
    /// A value Core believes the setting has is asked too: only speech knows
    /// what runs, and answers at once where nothing differs.
    ///
    /// Its callers are the commands of the synthesizer settings ring
    /// ([`synth_settings_ring`](crate::features::synth_settings_ring)). They
    /// take `id` and `value` from
    /// [`Core::ring_settings`](crate::Core::ring_settings), so one it does not
    /// list is a defect, and is not asked.
    pub fn ask_speech_setting(&mut self, id: &SettingId, value: &SettingValue, _press: &Pressed) {
        self.with_turn(true, |shared, turn| {
            shared.ask_speech_setting(turn.borrow().trace(), id, value);
        });
    }
}

impl Shared {
    fn ask_speech_setting(&mut self, trace: TraceId, id: &SettingId, value: &SettingValue) {
        let found = self.core.ring_settings();
        let found = found
            .into_iter()
            .flatten()
            .find(|setting| setting.which() == id);
        if found.and_then(|setting| setting.holding(value)).is_none() {
            let unusable = Decision::UnusableSetting(id.clone(), Some(value.clone()));
            return self.log_of(trace, unusable);
        }
        let request = self.core.mint();
        // One that has a setting runs.
        let SpeechSettings::Runs(runs) = &mut self.core.reducer.speech_settings else {
            return;
        };
        let mut steps = runs.asked.take().map_or_else(BTreeMap::new, |it| it.steps);
        steps
            .entry(id.clone())
            .and_modify(|steps| steps.step(value.clone()))
            .or_insert_with(|| Steps::first(value.clone()));
        let running = Some((&runs.synthesizer, &steps));
        let asked = self.core.settings.speech_wanted(running);
        runs.asked = Some(Asked { request, steps });
        let ask = SpeechAsk::ApplySpeech { request, asked };
        self.effects.push(Effect::Speech(ask));
    }

    /// Takes the answer to Core's first request, that `running` runs. Nothing
    /// is saved by it: a value it lacks was dropped as the synthesizer started.
    /// The page that waited for it shows.
    pub(in crate::machinery) fn speech_runs(&mut self, running: RunningSynth) {
        let (answered, unusable) = settings_of(&running);
        let logged = unusable.into_iter().map(|each| Effect::Log(None, each));
        self.effects.extend(logged);
        let runs = SpeechSettings::Runs(Runs {
            synthesizer: running.synthesizer,
            answered,
            asked: None,
        });
        match std::mem::replace(&mut self.core.reducer.speech_settings, runs) {
            SpeechSettings::Starting {
                open: Some(page), ..
            } => {
                let shown = self.core.shown();
                self.tell_dialog(ToDialog::Show { page, shown });
            }
            SpeechSettings::Starting { open: None, .. } | SpeechSettings::Runs(_) => {}
        }
    }

    /// Takes a later answer, in its job's turn, and saves each value that runs
    /// and was asked for since the last one taken, though a newer step replaced
    /// it: NVDA's ring puts every step in its configuration
    /// (`nvda/source/synthSettingsRing.py` 63 to 65). An answer to any but the
    /// newest request is late, and changes nothing.
    fn speech_answered(&mut self, trace: TraceId, request: RequestNumber, running: &RunningSynth) {
        let SpeechSettings::Runs(runs) = &mut self.core.reducer.speech_settings else {
            return self.log_of(trace, Decision::Late(request));
        };
        let Some(asked) = runs.asked.take_if(|asked| asked.request == request) else {
            return self.log_of(trace, Decision::Late(request));
        };
        let (answered, mut logged) = settings_of(running);
        runs.answered = answered;
        let mut taken = Vec::new();
        for (id, steps) in asked.steps {
            let now = runs.answered(&id).map(RingSetting::value);
            if now.as_ref() != Some(&steps.newest) {
                logged.push(Decision::SettingNotTaken {
                    synthesizer: runs.synthesizer.clone(),
                    setting: id.clone(),
                    asked: steps.newest.clone(),
                    runs: now.clone(),
                });
            }
            if let Some(now) = now.filter(|now| steps.asked(now)) {
                taken.push((id, now));
            }
        }
        let wrote = self.core.settings.write_speech(&runs.synthesizer, taken);
        if wrote == Wrote::Base {
            self.save(None);
        }
        for decision in logged {
            self.log_of(trace, decision);
        }
    }
}

/// The job of speech's answer to a change: only the running job writes Core's
/// records (`docs/porting/readme.md`, "Queue first").
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Job {
    pub(in crate::machinery) request: RequestNumber,
    pub(in crate::machinery) running: RunningSynth,
}

impl From<Job> for crate::features::Job {
    fn from(job: Job) -> Self {
        Self::SpeechAnswered(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        "speech answered"
    }

    fn about(&self) -> About {
        About::NOTHING
    }

    fn run(self, cx: Cx) -> Running {
        Box::pin(async move {
            cx.with_turn(true, |shared, turn| {
                let trace = turn.borrow().trace();
                shared.speech_answered(trace, self.request, &self.running);
            });
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::synth::SettingValue::Number;

    use super::Steps;

    /// A key held down, back and forth, and at the end of the range: each value
    /// is held once, so the steps grow only to the values the setting can have.
    #[test]
    fn a_value_asked_again_and_again_is_held_once() {
        let mut steps = Steps::first(Number(50));
        for _ in 0..3 {
            for value in (50..=100).chain([100, 100]).chain((50..100).rev()) {
                steps.step(Number(value));
                assert_eq!(steps.newest, Number(value));
                assert!(!steps.replaced.contains(&steps.newest));
            }
        }
        assert_eq!(steps.replaced.len(), 50);
        assert!((50..=100).all(|value| steps.asked(&Number(value))));
        assert!(!steps.asked(&Number(49)));
    }
}
