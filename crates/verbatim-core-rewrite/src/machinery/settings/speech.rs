//! The running synthesizer's settings: what speech last answered, what is laid
//! over the file, and the save of what was taken.
//!
//! A value laid over the file is stepped or tried ([`Claim`]). The ring steps, and
//! the settings dialog tries. A try is never saved: a keep of the dialog makes it a
//! step while speech owes an answer, and writes it where none is owed, and a cancel
//! ends it.
//!
//! While another synthesizer is switched to ([`Switching`]) there is nothing to lay
//! a value over: the ring's keys and the dialog's tries change nothing, and sounds
//! that follow the voice are played at their own volume.
//!
//! What was answered and what is asked are apart because one is in effect and the
//! other in flight. A step is saved only once speech has answered that it runs as asked, the last
//! step's or an earlier one's that the last did not replace after all. One
//! refused, clamped or dropped is logged; where what runs was never asked for,
//! the file keeps what the user had, as it does for any other value that changed
//! unasked, such as one a restart dropped.

use std::collections::BTreeMap;

use verbatim_model::synth::{RunningSynth, SettingDescriptor, SettingId, SettingValue, SynthId};
use verbatim_model::{ShownValue, TraceId};
use verbatim_protocol::peer::RequestNumber;
use verbatim_protocol::speech::SpeechAsk;
use verbatim_settings::dialog::{
    Change, ChangeNumber, Notice, PageId, Problem, SettingAt, ToDialog, WaitingKeep,
};
use verbatim_settings::{ConfigValue, Rendering, SoundVolume, SpellingConfig};

use super::SettingsFile;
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
        /// What the user is told of in a box once a synthesizer runs to say it, so
        /// that it goes with this state and is told once.
        notice: Option<Notice>,
        /// The page of the settings dialog last asked for meanwhile, which shows
        /// once a synthesizer runs, so that no window opens without its controls.
        open: Option<PageId>,
    },
    /// A synthesizer runs.
    Runs(Runs),
    /// The user chose another: the one that ran has ended, and none runs until
    /// speech answers.
    Switching(Switching),
}

/// The switch to another synthesizer. The steps and the tries of the one that ran
/// ended with it, unsaved, since no answer will tell that they ran.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Switching {
    /// The number of its request.
    request: RequestNumber,
    /// The synthesizer chosen, which is in no file until it runs.
    to: SynthId,
    /// The dialog's change that asks for it.
    number: ChangeNumber,
    /// The page of the settings dialog last asked for meanwhile, which shows once a
    /// synthesizer runs, as in `Starting`.
    pub(super) open: Option<PageId>,
}

impl Switching {
    /// The synthesizer chosen.
    pub(super) const fn to(&self) -> &SynthId {
        &self.to
    }
}

/// The synthesizer that runs.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Runs {
    synthesizer: SynthId,
    /// Its settings as speech last answered, in its own order.
    answered: Vec<RingSetting>,
    /// What is laid over the file.
    over: Over,
}

/// The values laid over the file's.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Over {
    /// Speech has answered all it was asked.
    Answered {
        /// The dialog's tries, each at the value that runs.
        tries: BTreeMap<SettingId, Try>,
    },
    /// Speech owes an answer, which only the answer to the newest request is.
    Asked {
        /// The newest request.
        request: RequestNumber,
        /// The dialog's newest change that speech's answer is to answer, if any, and
        /// every earlier one with it: a try, also one that a step or a keep has
        /// made a step since, or one that a cancel undid, which is laid over
        /// nothing any more and may have had an answer of its own before.
        owed: Option<ChangeNumber>,
        /// Each setting this request and those it replaced named a value of the
        /// user's for. This one names them all, so its answer tells what became of
        /// each. There is none where a cancel undid the last.
        claims: Claims,
    },
}

type Claims = BTreeMap<SettingId, Claim>;

/// A setting's value while speech owes an answer.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Claim {
    /// The ring's, or a try the user kept: saved once it runs.
    Stepped(Steps),
    /// The settings dialog's: never saved.
    Tried(Try),
}

/// A try of the settings dialog.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Try {
    /// The dialog's change that asked for it.
    change: ChangeNumber,
    /// The value asked, and once speech has answered, the one that runs.
    value: SettingValue,
}

impl Claim {
    /// The value wanted.
    const fn newest(&self) -> &SettingValue {
        match self {
            Self::Stepped(steps) => &steps.newest,
            Self::Tried(tried) => &tried.value,
        }
    }

    /// The ring asks for `value`: alone, where the value before it was a try.
    fn step(&mut self, value: SettingValue) {
        match self {
            Self::Stepped(steps) => steps.step(value),
            Self::Tried(_) => *self = Self::Stepped(Steps::first(value)),
        }
    }
}

impl Over {
    const NOTHING: Self = Self::Answered {
        tries: BTreeMap::new(),
    };

    /// All it lays over the file, taken out for the next request or for the
    /// answer, with the try that is owed one.
    fn take(&mut self) -> (Option<ChangeNumber>, Claims) {
        match std::mem::replace(self, Self::NOTHING) {
            Self::Answered { tries } => {
                let tries = tries.into_iter();
                let claims = tries.map(|(id, tried)| (id, Claim::Tried(tried)));
                (None, claims.collect())
            }
            Self::Asked { owed, claims, .. } => (owed, claims),
        }
    }

    /// Each setting it lays a value over, with the one wanted.
    fn wanted(&self) -> Vec<(&SettingId, &SettingValue)> {
        match self {
            Self::Answered { tries } => {
                let tries = tries.iter();
                tries.map(|(id, tried)| (id, &tried.value)).collect()
            }
            Self::Asked { claims, .. } => {
                let claims = claims.iter();
                claims.map(|(id, claim)| (id, claim.newest())).collect()
            }
        }
    }

    /// Whether the dialog has a try in it.
    fn has_a_try(&self) -> bool {
        match self {
            Self::Answered { tries } => !tries.is_empty(),
            Self::Asked { claims, .. } => claims
                .values()
                .any(|claim| matches!(claim, Claim::Tried(_))),
        }
    }

    /// The user keeps every try. Those that run end here, for the file to take. One
    /// not yet answered becomes a step, so that it is saved only once it runs.
    fn keep(&mut self) -> BTreeMap<SettingId, SettingValue> {
        match self {
            Self::Answered { tries } => {
                let tries = std::mem::take(tries).into_iter();
                tries.map(|(id, tried)| (id, tried.value)).collect()
            }
            Self::Asked { claims, .. } => {
                for claim in claims.values_mut() {
                    if let Claim::Tried(tried) = claim {
                        *claim = Claim::Stepped(Steps::first(tried.value.clone()));
                    }
                }
                BTreeMap::new()
            }
        }
    }
}

/// The values asked of one setting since the last answer Core took. Each is
/// here once, so there are never more than the setting can have, however long
/// a key is held.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Steps {
    /// Those a newer step replaced, in no order that counts. Speech goes back
    /// to one of them where a host ran it and the newest is refused.
    replaced: Vec<SettingValue>,
    /// The one wanted, never among the replaced.
    newest: SettingValue,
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
/// have, which is left out. A limit: so is a choice whose value is not among its
/// options, which NVDA shows with nothing chosen; no synthesizer of today's has one.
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

    /// The synthesizer that runs.
    pub(super) const fn synthesizer(&self) -> &SynthId {
        &self.synthesizer
    }

    /// The user keeps the dialog's tries: those for the file to take now.
    pub(super) fn keep_tries(&mut self) -> BTreeMap<SettingId, SettingValue> {
        self.over.keep()
    }

    /// `setting` at the value asked of it or tried, if one is.
    fn as_wanted(&self, setting: &RingSetting) -> RingSetting {
        let over = self.over.wanted().into_iter();
        let mut of = over.filter(|(id, _)| *id == setting.which());
        let wanted = of
            .next()
            .and_then(|(_, value)| setting.clone().holding(value));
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

/// Puts `values` into `file`'s section of `synthesizer`.
pub(super) fn put_speech(
    file: &mut SettingsFile,
    synthesizer: &SynthId,
    values: impl IntoIterator<Item = (SettingId, SettingValue)>,
) {
    for (id, value) in values {
        let sections = &mut file.speech.synth_settings;
        let section = sections.entry(synthesizer.0.clone()).or_default();
        section.insert(id.0, ConfigValue::from(value));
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
    /// listed one, which is the one asked for first, and in a switch the one chosen.
    fn spelling(&self) -> SpellingConfig {
        let speech = &self.settings.file().speech;
        match &self.reducer.speech_settings {
            SpeechSettings::Starting { .. } => {
                speech.spelling_of(&self.settings.first_synthesizer().0)
            }
            SpeechSettings::Runs(runs) => speech.spelling_of(&runs.synthesizer.0),
            SpeechSettings::Switching(switching) => speech.spelling_of(&switching.to.0),
        }
    }

    /// The running synthesizer's settings, in its own order, each at the value
    /// last asked of it or tried, or else the one speech last answered; none while no
    /// synthesizer runs, at the start or in a switch.
    ///
    /// Core is not told of a value a restart drops, since only a request is
    /// answered. Until the next one is, such a setting is read here at its
    /// older value.
    #[must_use]
    pub fn ring_settings(&self) -> Option<Vec<RingSetting>> {
        match &self.reducer.speech_settings {
            SpeechSettings::Starting { .. } | SpeechSettings::Switching(_) => None,
            SpeechSettings::Runs(runs) => {
                let settings = runs.answered.iter();
                Some(settings.map(|setting| runs.as_wanted(setting)).collect())
            }
        }
    }
}

impl crate::Core {
    /// What the dialog's try of `change` is, of a synthesizer's own setting.
    ///
    /// # Errors
    ///
    /// The problem, where the synthesizer does not run, or has no such setting, or
    /// the setting cannot have the value.
    pub(super) fn tried(&self, change: &Change) -> Result<(SettingId, SettingValue), Problem> {
        let not_running = || Problem::NotRunning(change.setting.clone());
        let SpeechSettings::Runs(runs) = &self.reducer.speech_settings else {
            return Err(not_running());
        };
        let own = change.setting.among(&runs.synthesizer);
        let own = own.ok_or_else(not_running)?;
        let mut settings = runs.answered.iter();
        let setting = settings
            .find(|setting| setting.which().0 == own)
            .ok_or_else(|| Problem::NoSuchSetting(change.setting.clone()))?;
        let value = change.value.taken();
        let value = value.and_then(|value| setting.clone().holding(&value));
        let tried = value.ok_or_else(|| Problem::NotAllowed(change.setting.clone()))?;
        Ok((tried.which().clone(), tried.value()))
    }

    /// The running synthesizer's volume, which sounds may follow
    /// (`verbatim_settings::SoundSettings::heard_at`): none while none runs,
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
        self.ask_speech(|claims| {
            claims
                .entry(id.clone())
                .and_modify(|claim| claim.step(value.clone()))
                .or_insert_with(|| Claim::Stepped(Steps::first(value.clone())));
            None
        });
    }

    /// Asks speech for the file's values with what is laid over them, once `change`
    /// has changed that. `change` gives the dialog's change that the answer is to
    /// answer, if there is one. One owed before stays so unless this is newer,
    /// whose answer settles it.
    fn ask_speech(&mut self, change: impl FnOnce(&mut Claims) -> Option<ChangeNumber>) {
        let request = self.core.mint();
        // Its callers found a synthesizer that runs.
        let SpeechSettings::Runs(runs) = &mut self.core.reducer.speech_settings else {
            return;
        };
        let (owed, mut claims) = runs.over.take();
        let owed = owed.max(change(&mut claims));
        runs.over = Over::Asked {
            request,
            owed,
            claims,
        };
        let over = runs.over.wanted();
        let settings = &self.core.settings;
        let asked = settings.speech_wanted(&[&runs.synthesizer], &over);
        let ask = SpeechAsk::ApplySpeech { request, asked };
        self.effects.push(Effect::Speech(ask));
    }

    /// Has `tries` heard, the dialog's `change`, which speech's answer
    /// answers. A step not yet answered that one replaces goes unsaved, since no
    /// answer will tell that it ran.
    pub(super) fn try_speech(
        &mut self,
        change: ChangeNumber,
        tries: Vec<(SettingId, SettingValue)>,
    ) {
        self.ask_speech(|claims| {
            let tries = tries.into_iter();
            claims.extend(tries.map(|(id, value)| (id, Claim::Tried(Try { change, value }))));
            Some(change)
        });
    }

    /// The dialog closes: every try the user did not keep ends, and speech is asked
    /// for what it was laid over. Without one nothing is asked. A dialog opened again
    /// before speech answers shows what still runs, so the newest try undone is
    /// answered then, though it was before.
    pub(super) fn cancel_tries(&mut self) {
        let has = match &self.core.reducer.speech_settings {
            SpeechSettings::Starting { .. } | SpeechSettings::Switching(_) => false,
            SpeechSettings::Runs(runs) => runs.over.has_a_try(),
        };
        if has {
            self.ask_speech(|claims| {
                let mut undone = None;
                claims.retain(|_, claim| match claim {
                    Claim::Stepped(_) => true,
                    Claim::Tried(tried) => {
                        undone = undone.max(Some(tried.change));
                        false
                    }
                });
                undone
            });
        }
    }

    /// The user chooses the synthesizer `to`, in the dialog's change `number`, while
    /// one runs. The choice is written only once it runs: at once where it is the one
    /// that does, which goes on as it is.
    pub(super) fn choose_synthesizer(&mut self, number: ChangeNumber, to: SynthId) {
        // Its caller found one that runs.
        let SpeechSettings::Runs(runs) = &self.core.reducer.speech_settings else {
            return;
        };
        if runs.synthesizer == to {
            return self.keep_synthesizer(number, to);
        }
        let asked = self
            .core
            .settings
            .speech_wanted(&[&to, &runs.synthesizer], &[]);
        let request = self.core.mint();
        self.core.reducer.speech_settings = SpeechSettings::Switching(Switching {
            request,
            to,
            number,
            open: None,
        });
        let ask = SpeechAsk::ApplySpeech { request, asked };
        self.effects.push(Effect::Speech(ask));
    }

    /// Writes `chosen`, which runs, as the user's choice, and answers the change
    /// `number` once that is saved, though it was the choice before, as any keep.
    fn keep_synthesizer(&mut self, number: ChangeNumber, SynthId(chosen): SynthId) {
        let mut file = self.core.settings.file().clone();
        file.speech.synthesizer = Some(chosen);
        self.replace_file(file);
        self.save(Some(WaitingKeep::Whole(number)));
    }

    /// `running` runs from now on, with nothing laid over the file. The answer is
    /// what was before, and what of `running` cannot be used.
    fn now_runs(&mut self, running: RunningSynth) -> (SpeechSettings, Vec<Decision>) {
        let (answered, unusable) = settings_of(&running);
        self.core.features.synth_settings_ring.runs_with(&answered);
        let runs = SpeechSettings::Runs(Runs {
            synthesizer: running.synthesizer,
            answered,
            over: Over::NOTHING,
        });
        let before = std::mem::replace(&mut self.core.reducer.speech_settings, runs);
        (before, unusable)
    }

    /// Shows the page that waited for a synthesizer to run, if one did.
    fn show_held(&mut self, held: Option<PageId>) {
        if let Some(page) = held {
            let shown = self.core.shown();
            self.tell_dialog(ToDialog::Show { page, shown });
        }
    }

    /// Takes the answer to Core's first request, that `running` runs. Nothing
    /// is saved by it: a value it lacks was dropped as the synthesizer started.
    /// The box that waited for it is told of, and then the page that did shows, which
    /// the box refuses, as it does one asked for while it is up.
    pub(in crate::machinery) fn speech_runs(&mut self, running: RunningSynth) {
        let (before, unusable) = self.now_runs(running);
        let logged = unusable.into_iter().map(|each| Effect::Log(None, each));
        self.effects.extend(logged);
        match before {
            SpeechSettings::Starting { notice, open, .. } => {
                if let Some(notice) = notice {
                    self.tell_dialog(ToDialog::Notice(notice));
                }
                self.show_held(open);
            }
            // Its caller found the start.
            SpeechSettings::Runs(_) | SpeechSettings::Switching(_) => {}
        }
    }

    /// Takes the answer to a switch. Only where the synthesizer chosen runs is it
    /// written, as NVDA's `isFallback` has it (`nvda/source/synthDriverHandler.py`
    /// 543 and 544); otherwise the dialog is told that it could not be used, before
    /// the page that waited shows.
    fn switched(&mut self, trace: TraceId, running: RunningSynth) {
        let used = running.synthesizer.clone();
        let (before, unusable) = self.now_runs(running);
        for decision in unusable {
            self.log_of(trace, decision);
        }
        let SpeechSettings::Switching(Switching {
            to, number, open, ..
        }) = before
        else {
            // Its caller found the switch.
            return;
        };
        if used == to {
            self.keep_synthesizer(number, to);
        } else {
            let (setting, value) = (SettingAt::synthesizer(), ConfigValue::Text(to.0));
            let problems = vec![Problem::CouldNotUse(Change { setting, value })];
            self.log_of(trace, Decision::ChangeRefused(number, problems.clone()));
            self.answer_dialog(number, problems);
        }
        self.show_held(open);
    }

    /// Takes a later answer, in its job's turn, and saves each value that runs
    /// and was asked for since the last one taken, though a newer step replaced
    /// it: NVDA's ring puts every step in its configuration
    /// (`nvda/source/synthSettingsRing.py` 63 to 65). A try goes on at the value
    /// that runs, and the dialog is told, whose control shows it. An answer to any
    /// but the newest request is late, and changes nothing.
    fn speech_answered(&mut self, trace: TraceId, request: RequestNumber, running: RunningSynth) {
        let runs = match &mut self.core.reducer.speech_settings {
            SpeechSettings::Runs(runs) => runs,
            SpeechSettings::Switching(switching) if switching.request == request => {
                return self.switched(trace, running);
            }
            SpeechSettings::Switching(_) | SpeechSettings::Starting { .. } => {
                return self.log_of(trace, Decision::Late(request));
            }
        };
        match &runs.over {
            Over::Asked {
                request: newest, ..
            } if *newest == request => {}
            Over::Asked { .. } | Over::Answered { .. } => {
                return self.log_of(trace, Decision::Late(request));
            }
        }
        let (owed, claims) = runs.over.take();
        let (answered, mut logged) = settings_of(&running);
        self.core.features.synth_settings_ring.runs_with(&answered);
        runs.answered = answered;
        let mut taken = Vec::new();
        let mut tries = BTreeMap::new();
        for (id, claim) in claims {
            let now = runs.answered(&id).map(RingSetting::value);
            if now.as_ref() != Some(claim.newest()) {
                logged.push(Decision::SettingNotTaken {
                    synthesizer: runs.synthesizer.clone(),
                    setting: id.clone(),
                    asked: claim.newest().clone(),
                    runs: now.clone(),
                });
            }
            // One that speech tells no usable value of is laid over nothing.
            let Some(now) = now else { continue };
            match claim {
                Claim::Stepped(steps) if steps.asked(&now) => taken.push((id, now)),
                Claim::Stepped(_) => {}
                Claim::Tried(Try { change, value: _ }) => {
                    tries.insert(id, Try { change, value: now });
                }
            }
        }
        runs.over = Over::Answered { tries };
        // Into the base, since no profile holds speech's values yet.
        // TODO(port): into the profile that was on top (docs/roadmap/profiles.md).
        let mut file = self.core.settings.file().clone();
        put_speech(&mut file, &runs.synthesizer, taken);
        if file != *self.core.settings.file() {
            self.replace_file(file);
            self.save(None);
        }
        if let Some(number) = owed {
            self.answer_dialog(number, Vec::new());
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
                shared.speech_answered(trace, self.request, self.running);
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
