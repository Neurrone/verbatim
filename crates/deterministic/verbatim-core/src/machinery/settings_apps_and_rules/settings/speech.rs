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
//! other in flight. Of the values asked of a setting before an answer, only the
//! newest is held, and a step is saved only once speech has answered that it runs.
//! One refused, clamped or dropped is logged, and the file keeps what the user had,
//! also where an earlier step runs instead, as it does for any
//! value that changed unasked, such as one a restart dropped.

use std::collections::BTreeMap;

use verbatim_model::TraceId;
use verbatim_model::synth::{RunningSynth, Setting, SettingId, SettingValue, SynthId};
use verbatim_protocol::peer::RequestNumber;
use verbatim_protocol::speech::SpeechAsk;
use verbatim_settings::dialog::{
    Change, ChangeNumber, Notice, PageId, Problem, SettingAt, ToDialog, WaitingKeep,
};
use verbatim_settings::{ConfigValue, Rendering, SoundVolume, SpellingConfig};

use super::SettingsFile;
use crate::machinery::commands_and_events::commands::Pressed;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::queue::{Entry, Running};
use crate::machinery::reducer::started::About;
use crate::machinery::reducer::{Decision, Effect, Lifetime, Shared};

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
    /// It as speech last answered.
    answered: RunningSynth,
    /// What is laid over the file.
    over: Over,
}

/// The values laid over the file's.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Over {
    /// Speech has answered all it was asked.
    Answered {
        /// The dialog's tries, each at the value that runs.
        tries: BTreeMap<SettingId, SettingValue>,
    },
    /// Speech owes an answer, which only the answer to the newest request is.
    Asked {
        /// The newest request.
        request: RequestNumber,
        /// The dialog's newest change that speech's answer is to answer, if any, and
        /// every earlier one with it: a try, also one that a step or a keep has
        /// made a step since, or one that a cancel undid.
        owed: Option<ChangeNumber>,
        /// Each setting this request and those it replaced named a value of the
        /// user's for. This one names them all, so its answer tells what became of
        /// each. There is none where a cancel undid the last.
        claims: Claims,
    },
}

type Claims = BTreeMap<SettingId, Claim>;

/// The newest value asked of a setting while speech owes an answer.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Claim {
    /// The ring's, or a try the user kept: saved once it runs.
    Stepped(SettingValue),
    /// The settings dialog's: never saved.
    Tried(SettingValue),
}

impl Claim {
    const fn value(&self) -> &SettingValue {
        match self {
            Self::Stepped(value) | Self::Tried(value) => value,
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
                let claims = tries.map(|(id, value)| (id, Claim::Tried(value)));
                (None, claims.collect())
            }
            Self::Asked { owed, claims, .. } => (owed, claims),
        }
    }

    /// Each setting it lays a value over, with the one wanted.
    fn wanted(&self) -> Vec<(&SettingId, &SettingValue)> {
        match self {
            Self::Answered { tries } => tries.iter().collect(),
            Self::Asked { claims, .. } => {
                let claims = claims.iter();
                claims.map(|(id, claim)| (id, claim.value())).collect()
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
            Self::Answered { tries } => std::mem::take(tries),
            Self::Asked { claims, .. } => {
                for claim in claims.values_mut() {
                    if let Claim::Tried(value) = claim {
                        *claim = Claim::Stepped(value.clone());
                    }
                }
                BTreeMap::new()
            }
        }
    }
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
    fn answered(&self, id: &SettingId) -> Option<&Setting> {
        let mut settings = self.answered.settings.iter();
        settings.find(|setting| setting.which() == id)
    }

    /// The synthesizer that runs.
    pub(super) const fn synthesizer(&self) -> &SynthId {
        &self.answered.synthesizer
    }

    /// The user keeps the dialog's tries: those for the file to take now.
    pub(super) fn keep_tries(&mut self) -> BTreeMap<SettingId, SettingValue> {
        self.over.keep()
    }

    /// `setting` at the value asked of it or tried, if one is.
    fn as_wanted(&self, setting: &Setting) -> Setting {
        let over = self.over.wanted().into_iter();
        let mut of = over.filter(|(id, _)| *id == setting.which());
        let wanted = of
            .next()
            .and_then(|(_, value)| setting.clone().holding(value).ok());
        wanted.unwrap_or_else(|| setting.clone())
    }

    /// The synthesizer with its settings, each at the value asked of it.
    pub(super) fn shown(&self) -> RunningSynth {
        let settings = self.answered.settings.iter();
        RunningSynth {
            synthesizer: self.synthesizer().clone(),
            settings: settings.map(|setting| self.as_wanted(setting)).collect(),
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
        let sections = &mut file.per_profile.speech.synth_settings;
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
            options: file.per_profile.theme.options(),
            loudness: file.per_profile.audio.sounds().heard_at(voice),
            // TODO(port): say-all's record answers here once its reading
            // is back (docs/roadmap/review.md).
            say_all: false,
        }
    }

    /// How the running synthesizer says characters: before one runs, the first
    /// listed one, which is the one asked for first, and in a switch the one chosen.
    fn spelling(&self) -> SpellingConfig {
        let speech = &self.settings.file().per_profile.speech;
        match &self.reducer.speech_settings {
            SpeechSettings::Starting { .. } => {
                speech.spelling_of(&self.settings.first_synthesizer().0)
            }
            SpeechSettings::Runs(runs) => speech.spelling_of(&runs.synthesizer().0),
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
    pub fn ring_settings(&self) -> Option<Vec<Setting>> {
        match &self.reducer.speech_settings {
            SpeechSettings::Starting { .. } | SpeechSettings::Switching(_) => None,
            SpeechSettings::Runs(runs) => Some(runs.shown().settings),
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
        let own = change.setting.among(runs.synthesizer());
        let own = own.ok_or_else(not_running)?;
        let mut settings = runs.answered.settings.iter();
        let setting = settings
            .find(|setting| setting.which().0 == own)
            .ok_or_else(|| Problem::NoSuchSetting(change.setting.clone()))?;
        let value = change.value.taken();
        let value = value.and_then(|value| setting.clone().holding(&value).ok());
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
        let mut settings = runs.answered.settings.iter();
        let volume = settings.find(|it| it.which().0 == VOLUME)?;
        match runs.as_wanted(volume) {
            Setting::Number { value, .. } => Some(SoundVolume::new(value.into())),
            Setting::Choice { .. } | Setting::Toggle { .. } => None,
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
        if found.is_none_or(|setting| setting.holding(value).is_err()) {
            let unusable = Decision::UnusableSetting(id.clone(), value.clone());
            return self.log_of(trace, unusable);
        }
        self.ask_speech(|claims| {
            claims.insert(id.clone(), Claim::Stepped(value.clone()));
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
        let asked = settings.speech_wanted(&[runs.synthesizer()], &over);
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
            claims.extend(tries.map(|(id, value)| (id, Claim::Tried(value))));
            Some(change)
        });
    }

    /// The dialog closes: every try the user did not keep ends, and speech is asked
    /// for what it was laid over. Without one nothing is asked. No answer tells the
    /// dialog of it, so one opened again before speech has gone back shows what still
    /// ran then, until Core next answers it.
    pub(super) fn cancel_tries(&mut self) {
        let has = match &self.core.reducer.speech_settings {
            SpeechSettings::Starting { .. } | SpeechSettings::Switching(_) => false,
            SpeechSettings::Runs(runs) => runs.over.has_a_try(),
        };
        if has {
            self.ask_speech(|claims| {
                claims.retain(|_, claim| matches!(claim, Claim::Stepped(_)));
                None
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
        if *runs.synthesizer() == to {
            return self.keep_synthesizer(number, to);
        }
        let asked = self
            .core
            .settings
            .speech_wanted(&[&to, runs.synthesizer()], &[]);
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
        file.per_profile.speech.synthesizer = Some(chosen);
        self.replace_file(file);
        self.save(Some(WaitingKeep::Whole(number)));
    }

    /// `running` runs from now on, with nothing laid over the file. The answer is
    /// what was before.
    fn now_runs(&mut self, running: RunningSynth) -> SpeechSettings {
        let ring = &mut self.core.features.synth_settings_ring;
        ring.runs_with(&running.settings);
        let runs = SpeechSettings::Runs(Runs {
            answered: running,
            over: Over::NOTHING,
        });
        std::mem::replace(&mut self.core.reducer.speech_settings, runs)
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
    /// The page that waited for it shows before the box that did is told of, since a
    /// box refuses a page that comes while it is up.
    pub(in crate::machinery) fn speech_runs(&mut self, running: RunningSynth) {
        match self.now_runs(running) {
            SpeechSettings::Starting { notice, open, .. } => {
                self.show_held(open);
                if let Some(notice) = notice {
                    self.tell_dialog(ToDialog::Notice(notice));
                }
            }
            // Its caller found the start.
            SpeechSettings::Runs(_) | SpeechSettings::Switching(_) => {}
        }
    }

    /// Takes the answer to a switch. Only where the synthesizer chosen runs is it
    /// written, as NVDA's `isFallback` has it (`nvda/source/synthDriverHandler.py`
    /// 543 and 544); otherwise the dialog is told that it could not be used, after
    /// the page that waited shows, as in [`Self::speech_runs`].
    fn switched(&mut self, trace: TraceId, running: RunningSynth) {
        let used = running.synthesizer.clone();
        let SpeechSettings::Switching(Switching {
            to, number, open, ..
        }) = self.now_runs(running)
        else {
            // Its caller found the switch.
            return;
        };
        if used == to {
            self.keep_synthesizer(number, to);
            self.show_held(open);
        } else {
            self.show_held(open);
            let (setting, value) = (SettingAt::synthesizer(), ConfigValue::Text(to.0));
            let problems = vec![Problem::CouldNotUse(Change { setting, value })];
            self.log_of(trace, Decision::ChangeRefused(number, problems.clone()));
            self.answer_dialog(number, problems);
        }
    }

    /// Takes a later answer, in its job's turn, and saves each value that runs
    /// as it was last stepped to. A try goes on at the value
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
        let ring = &mut self.core.features.synth_settings_ring;
        ring.runs_with(&running.settings);
        runs.answered = running;
        let mut logged = Vec::new();
        let mut taken = Vec::new();
        let mut tries = BTreeMap::new();
        for (id, claim) in claims {
            let now = runs.answered(&id).map(Setting::value);
            if now.as_ref() != Some(claim.value()) {
                logged.push(Decision::SettingNotTaken {
                    synthesizer: runs.synthesizer().clone(),
                    setting: id.clone(),
                    asked: claim.value().clone(),
                    runs: now.clone(),
                });
            }
            // One the synthesizer has no more is laid over nothing.
            let Some(now) = now else { continue };
            match claim {
                Claim::Stepped(asked) if asked == now => taken.push((id, now)),
                Claim::Stepped(_) => {}
                Claim::Tried(_) => {
                    tries.insert(id, now);
                }
            }
        }
        runs.over = Over::Answered { tries };
        // Into the base, since no profile holds speech's values yet.
        // TODO(port): into the profile that was on top (docs/roadmap/profiles.md).
        let mut file = self.core.settings.file().clone();
        put_speech(&mut file, runs.synthesizer(), taken);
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
