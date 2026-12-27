//! The running synthesizer's settings: what speech last answered, what is
//! asked of it and not yet answered, and the save of what was taken.
//!
//! The two are apart because one is in effect and the other in flight. A value
//! asked is saved only once speech has answered that it runs as asked. One
//! refused, clamped or dropped is logged, and the file keeps what the user had;
//! so does any other value that changed unasked, such as one a restart dropped.

use std::collections::BTreeMap;

use verbatim_model::synth::{
    RunningSynth, SettingDescriptor, SettingId, SettingValue, SynthId, SynthRequest, Wanted,
};
use verbatim_model::{ShownValue, TraceId};
use verbatim_protocol::peer::{EventKind, RequestNumber};
use verbatim_settings::{ConfigValue, SoundVolume, SpellingConfig};

use super::{Settings, Wrote};
use crate::machinery::commands::Pressed;
use crate::machinery::cx::Cx;
use crate::machinery::queue::{Entry, Running};
use crate::machinery::reducer::{Decision, Effect, Shared};
use crate::machinery::started::StartedPlace;

/// Speech's synthesizer, as Core knows it.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum SpeechSettings {
    /// Core's first request, of this number, is out: nothing has run yet.
    Starting(RequestNumber),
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
    /// Every value asked and not answered, by this request and those it
    /// replaced, each of which named its own alone. The answer to this one
    /// tells what became of them all. It is never empty.
    values: BTreeMap<SettingId, SettingValue>,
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
        /// Its lowest value.
        min: i32,
        /// Its highest value.
        max: i32,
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
        /// Each option's id with its display name.
        options: Vec<(String, String)>,
        /// The place of its value among them.
        at: usize,
    },
    /// On or off.
    Switch {
        /// Which setting.
        id: SettingId,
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
                min,
                max,
                normal_step,
                large_step,
                ..
            } => Self::Number {
                id,
                min,
                max,
                step: normal_step,
                large_step,
                value: min,
            },
            SettingDescriptor::Choice { id, options, .. } => Self::Choice { id, options, at: 0 },
            SettingDescriptor::Toggle { id, .. } => Self::Switch { id, on: false },
        };
        setting.holding(value)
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
        let asked = asked.and_then(|asked| asked.values.get(setting.which()));
        let wanted = asked.and_then(|value| setting.clone().holding(value));
        wanted.unwrap_or_else(|| setting.clone())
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
        let sections = &mut self.base.file.speech.synth_settings;
        let mut wrote = Wrote::Unchanged;
        for (id, value) in values {
            let value = ConfigValue::from(value);
            let section = sections.entry(synthesizer.0.clone()).or_default();
            if section.get(&id.0) != Some(&value) {
                section.insert(id.0, value);
                wrote = Wrote::Base;
            }
        }
        wrote
    }
}

impl crate::Core {
    /// How the running synthesizer says characters: before one runs, the first
    /// listed one, which is the one asked for first.
    pub(in crate::machinery) fn spelling(&self) -> SpellingConfig {
        let speech = &self.settings.file().speech;
        match &self.reducer.speech_settings {
            SpeechSettings::Starting(_) => speech.spelling_of(&self.settings.first_synthesizer().0),
            SpeechSettings::Runs(runs) => speech.spelling_of(&runs.synthesizer.0),
        }
    }

    /// The running synthesizer's settings, in its own order, each at the value
    /// last asked of it, or else the one speech last answered. There is none
    /// while no synthesizer runs yet.
    ///
    /// Core is not told of a value a restart drops, since only a request is
    /// answered. Until the next one is, such a setting is read here at its
    /// older value.
    #[must_use]
    pub fn ring_settings(&self) -> Vec<RingSetting> {
        match &self.reducer.speech_settings {
            SpeechSettings::Starting(_) => Vec::new(),
            SpeechSettings::Runs(runs) => {
                let settings = runs.answered.iter();
                settings.map(|setting| runs.as_wanted(setting)).collect()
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
    #[must_use]
    pub fn voice_volume(&self) -> Option<SoundVolume> {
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
    /// A value Core believes the setting has is asked too, since a restart may
    /// have dropped it: speech answers at once if it holds it, and gives it to
    /// the host if not.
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
        let found = found.into_iter().find(|setting| setting.which() == id);
        if found.and_then(|setting| setting.holding(value)).is_none() {
            let unusable = Decision::UnusableSetting(id.clone(), Some(value.clone()));
            return self.log_of(trace, unusable);
        }
        let request = self.core.mint();
        // One that has a setting runs.
        let SpeechSettings::Runs(runs) = &mut self.core.reducer.speech_settings else {
            return;
        };
        let mut values = runs.asked.take().map_or_else(BTreeMap::new, |it| it.values);
        values.insert(id.clone(), value.clone());
        // This value alone: speech holds those asked before it, and one it
        // dropped for crashing its hosts comes back only when asked anew.
        let wanted = Wanted {
            synthesizer: runs.synthesizer.clone(),
            settings: vec![(id.clone(), value.clone())],
        };
        runs.asked = Some(Asked { request, values });
        self.effects.push(Effect::ApplySpeech {
            request,
            asked: SynthRequest::Change(wanted),
        });
    }

    /// Takes the answer to Core's first request, that `running` runs. Nothing
    /// is saved by it: a value it lacks was dropped as the synthesizer started.
    pub(in crate::machinery) fn speech_runs(&mut self, running: RunningSynth) {
        let (answered, unusable) = settings_of(&running);
        let logged = unusable.into_iter().map(|each| Effect::Log(None, each));
        self.effects.extend(logged);
        self.core.reducer.speech_settings = SpeechSettings::Runs(Runs {
            synthesizer: running.synthesizer,
            answered,
            asked: None,
        });
    }

    /// Takes a later answer, in its job's turn, and saves each value asked that
    /// runs as asked. One to any but the newest request is late, and changes
    /// nothing.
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
        for (id, value) in asked.values {
            let now = runs.answered(&id).map(RingSetting::value);
            if now.as_ref() == Some(&value) {
                taken.push((id, value));
            } else {
                logged.push(Decision::SettingNotTaken {
                    synthesizer: runs.synthesizer.clone(),
                    setting: id,
                    asked: value,
                    runs: now,
                });
            }
        }
        let wrote = self.core.settings.write_speech(&runs.synthesizer, taken);
        if wrote == Wrote::Base {
            let file = self.core.settings.file().clone();
            self.effects.push(Effect::Save(Box::new(file)));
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

    fn about(&self) -> (Option<EventKind>, StartedPlace) {
        (None, StartedPlace::Nowhere)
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
