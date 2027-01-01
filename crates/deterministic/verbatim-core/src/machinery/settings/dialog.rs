//! Core's side of the settings dialog, whose messages are
//! [`verbatim_settings::dialog`]'s: what it shows, and what becomes of a change.
//!
//! A [`Keep`](How::Keep) is judged whole. With any problem nothing of it is taken
//! and it is answered at once; otherwise all of it is in the settings file in the
//! same step, and the answer comes with the saver's word ([`Posted::Saved`]), which
//! names it, so Core keeps no list of those that wait. It is saved though it
//! changes nothing, so that one after a failed save tries again. It keeps every
//! try too, and waits for speech at none.
//!
//! A [`Try`](How::Try) is of the running synthesizer's own settings, and is
//! answered with speech's answer (`settings/speech.rs`); one with a problem has
//! nothing tried and is answered at once.
//!
//! A keep of the synthesizer names nothing else, keeps no try, and waits for speech:
//! it is answered at once where another runs in its place, and by the saver's word
//! where the one chosen does.
//!
//! The audio device alone is judged by itself: the rest of a keep is taken though the
//! device cannot be, and the keep is answered once both are settled
//! (`settings/device.rs`).
//!
//! A setting whose value has to be tried first is never written here, since the
//! file holds none that did not run: the synthesizer, its own settings and the audio
//! device (`books/dev/src/explanation/design/settings.md`, "How a change is made").
//!
//! The command that saves the settings ([`Cx::save_configuration`]), which the menu's
//! item is too, waits for the saver's word as a keep does, and is told of it by speech
//! or by a box.
//!
//! [`Posted::Saved`]: crate::Posted::Saved

use std::borrow::Cow;

use verbatim_model::synth::{RunningSynth, SettingId, SettingValue, SynthId, SynthRequest, ids};
use verbatim_model::{Message, SegmentContent, TraceId};
use verbatim_protocol::peer::{NonEmpty, RequestNumber};
use verbatim_settings::dialog::{
    Change, ChangeNumber, Choice, FromDialog, How, Notice, PageId, Problem, SaveOutcome,
    SavingCommand, SettingAt, Shown, ToDialog, WaitingKeep, Words,
};
use verbatim_settings::{ConfigValue, Judge, Settings as SettingsFile};

use super::Settings;
use super::device::Named;
use super::speech::{SpeechSettings, put_speech};
use crate::machinery::cx::Cx;
use crate::machinery::message;
use crate::machinery::queue::{Entry, Running};
use crate::machinery::reducer::{Decision, Effect, Shared, ShellAct};
use crate::machinery::started::About;

impl crate::Core {
    /// What the dialog's windows show now.
    pub(super) fn shown(&self) -> Shown {
        let (in_use, synthesizer) = match &self.reducer.speech_settings {
            SpeechSettings::Starting { .. } => (self.settings.first_synthesizer(), None),
            SpeechSettings::Runs(runs) => {
                let running = runs.shown();
                (running.synthesizer.clone(), Some(running))
            }
            SpeechSettings::Switching(switching) => (switching.to().clone(), None),
        };
        shown(&self.settings, &in_use, synthesizer)
    }

    /// The synthesizer that `change` chooses.
    ///
    /// # Errors
    ///
    /// The problem, where none runs, so that one is being started already, or where
    /// it is not one of the list.
    fn chosen(&self, change: &Change) -> Result<SynthId, Problem> {
        let SpeechSettings::Runs(runs) = &self.reducer.speech_settings else {
            return Err(Problem::NotRunning(change.setting.clone()));
        };
        let listed = synthesizers(&self.settings, runs.synthesizer()).into_iter();
        let mut chosen = listed.filter(|one| ConfigValue::Text(one.0.clone()) == change.value);
        let chosen = chosen.next();
        chosen.ok_or_else(|| Problem::NotAllowed(change.setting.clone()))
    }
}

/// The synthesizers to choose from: Verbatim's own, and `in_use` and the one the
/// file names, which may be another's.
fn synthesizers(settings: &Settings, in_use: &SynthId) -> Vec<SynthId> {
    let mut listed: Vec<SynthId> = ids::ALL.map(SynthId::new).into();
    for other in [in_use, &settings.first_synthesizer()] {
        if !listed.contains(other) {
            listed.push(other.clone());
        }
    }
    listed
}

/// What the dialog's windows show of `settings`, `in_use` the synthesizer they are
/// shown for and `synthesizer` the one that runs.
fn shown(settings: &Settings, in_use: &SynthId, synthesizer: Option<RunningSynth>) -> Shown {
    let listed = synthesizers(settings, in_use).into_iter().map(choice);
    Shown {
        values: settings.file().shown(&in_use.0),
        choices: vec![(SettingAt::synthesizer(), listed.collect())],
        synthesizer,
    }
}

/// What Core tells the dialog and asks of speech by a settings file alone, before
/// anything has changed, while the synthesizer in use is `in_use`, none for the one the
/// file chooses: what a replay holds a setting against that its recording was made
/// without.
#[must_use]
pub fn told_by(file: &SettingsFile, in_use: Option<SynthId>) -> (Shown, SynthRequest) {
    let settings = Settings::new(file.clone());
    let in_use = in_use.unwrap_or_else(|| settings.first_synthesizer());
    let shown = shown(&settings, &in_use, None);
    (shown, settings.speech_wanted(&[&in_use], &[]))
}

/// A synthesizer in the list of them, by the name it is told of by elsewhere too.
fn choice(SynthId(value): SynthId) -> Choice {
    let label = ids::message(&value).map_or_else(
        || Words::Text(value.clone()),
        |message| Words::Message(Cow::Borrowed(message)),
    );
    Choice { value, label }
}

/// What is known of a change before the file's type judges it.
enum Sent {
    /// The file's type judges it.
    ToFile,
    /// The running synthesizer's setting can have the value.
    ToTry(SettingId, SettingValue),
    /// The keep names the audio device.
    ToDevice(Named),
    /// The keep chooses this synthesizer, and names nothing else.
    ToSwitch(SynthId),
    /// It can be neither tried nor kept now.
    Refused(Problem),
    /// Its setting is never sent so: each control sends a synthesizer's own as a
    /// try, any other as a keep, and the synthesizer in a keep of its own.
    Misrouted(Problem),
}

/// What `core` knows of `change`, sent as `how`, `alone` or with others.
fn sent(core: &crate::Core, change: &Change, how: How, alone: bool) -> Sent {
    let setting = || change.setting.clone();
    match (change.setting.judge(), how) {
        (None, _) => Sent::Refused(Problem::NoSuchSetting(setting())),
        (Some(Judge::Synthesizer), How::Try) => match core.tried(change) {
            Ok((id, value)) => Sent::ToTry(id, value),
            Err(problem) => Sent::Refused(problem),
        },
        (Some(Judge::Synthesizer), How::Keep) | (Some(Judge::File), How::Try) => {
            Sent::Misrouted(Problem::NotAllowed(setting()))
        }
        (Some(Judge::File), How::Keep) if change.setting == SettingAt::synthesizer() => {
            if !alone {
                return Sent::Misrouted(Problem::NotAllowed(setting()));
            }
            match core.chosen(change) {
                Ok(synthesizer) => Sent::ToSwitch(synthesizer),
                Err(problem) => Sent::Refused(problem),
            }
        }
        (Some(Judge::File), How::Keep) if change.setting == SettingAt::output_device() => {
            match core.device_named(change) {
                Ok(named) => Sent::ToDevice(named),
                Err(problem) => Sent::Refused(problem),
            }
        }
        (Some(Judge::File), How::Keep) => Sent::ToFile,
    }
}

impl Shared {
    /// Has the dialog told `told`.
    pub(super) fn tell_dialog(&mut self, told: ToDialog) {
        let told = ShellAct::Gui(told.into());
        self.effects.push(Effect::Act(told));
    }

    /// Answers the change `number` with what its windows are to show now.
    pub(super) fn answer_dialog(&mut self, number: ChangeNumber, problems: Vec<Problem>) {
        let shown = self.core.shown();
        self.tell_dialog(ToDialog::Answer {
            number,
            shown,
            problems,
        });
    }

    /// Takes what the dialog says, in its job's turn.
    pub(in crate::machinery) fn dialog_said(&mut self, trace: TraceId, said: FromDialog) {
        match said {
            FromDialog::Open { page } => match &mut self.core.reducer.speech_settings {
                SpeechSettings::Starting { open, .. } => *open = Some(page),
                // Select Synthesizer has no control of the synthesizer that runs.
                SpeechSettings::Switching(switching) if page != PageId::synthesizer() => {
                    switching.open = Some(page);
                }
                SpeechSettings::Runs(_) | SpeechSettings::Switching(_) => {
                    let shown = self.core.shown();
                    self.tell_dialog(ToDialog::Show { page, shown });
                }
            },
            FromDialog::Change {
                number,
                changes,
                how,
            } => self.change(trace, number, &changes, how),
            FromDialog::Cancel => self.cancel_tries(),
            FromDialog::SaveConfiguration => self.save_configuration(),
        }
    }

    /// Judges and takes the change `number`.
    fn change(&mut self, trace: TraceId, number: ChangeNumber, changes: &[Change], how: How) {
        let mut problems = Vec::new();
        let mut judged = Vec::new();
        let mut tries = Vec::new();
        let mut device = Named::InEffect;
        for change in changes {
            match sent(&self.core, change, how, changes.len() == 1) {
                Sent::ToSwitch(to) => return self.choose_synthesizer(number, to),
                Sent::ToTry(id, value) => tries.push((id, value)),
                Sent::ToDevice(named) => device = named,
                Sent::ToFile => judged.push(change.clone()),
                Sent::Refused(problem) => problems.push(problem),
                Sent::Misrouted(problem) => {
                    self.log_of(
                        trace,
                        Decision::MisroutedSetting(change.setting.clone(), how),
                    );
                    problems.push(problem);
                }
            }
        }
        match how {
            How::Try if problems.is_empty() && !tries.is_empty() => {
                return self.try_speech(number, tries);
            }
            How::Try => {}
            // No try is the file's, so only a keep is put to its type.
            How::Keep => match self.core.settings.file().with(&judged) {
                Ok(mut file) if problems.is_empty() => {
                    if let SpeechSettings::Runs(runs) = &mut self.core.reducer.speech_settings {
                        let kept = runs.keep_tries();
                        put_speech(&mut file, runs.synthesizer(), kept);
                    }
                    self.replace_file(file);
                    return self.save_with_device(trace, number, device);
                }
                Ok(_) => {}
                Err(more) => problems.extend(more),
            },
        }
        if !problems.is_empty() {
            self.log_of(trace, Decision::ChangeRefused(number, problems.clone()));
        }
        self.answer_dialog(number, problems);
    }

    /// The saver's word on the write that `keeps` waited for: each is answered,
    /// a keep with what went wrong with its device, if anything did.
    pub(in crate::machinery) fn saved(
        &mut self,
        keeps: NonEmpty<WaitingKeep>,
        written: SaveOutcome,
    ) {
        for kept in Vec::from(keeps) {
            let (number, mut problems) = match kept {
                WaitingKeep::Whole(number) => (number, Vec::new()),
                WaitingKeep::ButDevice { number, device } => (number, vec![*device]),
                WaitingKeep::Command(SavingCommand::SaveConfiguration) => {
                    self.configuration_saved(written);
                    continue;
                }
            };
            match written {
                SaveOutcome::Written => {}
                SaveOutcome::Failed(_) => problems.push(Problem::NotSaved),
            }
            self.answer_dialog(number, problems);
        }
    }

    /// The command that saves the settings, and the menu's item.
    fn save_configuration(&mut self) {
        let waits = WaitingKeep::Command(SavingCommand::SaveConfiguration);
        self.save(Some(waits));
    }

    /// What NVDA's `onSaveConfigurationCommand` tells of its save
    /// (`nvda/source/gui/__init__.py` 241 to 262): a message in the queue's turn, or a
    /// box, whose words are by the cause.
    fn configuration_saved(&mut self, written: SaveOutcome) {
        match written {
            SaveOutcome::Written => {
                let said = SegmentContent::Message(Message::ConfigurationSaved);
                self.queue(message::Job(said).into());
            }
            SaveOutcome::Failed(why) => self.tell_dialog(ToDialog::Notice(Notice::NotSaved(why))),
        }
    }
}

impl Cx {
    /// Has the settings file saved as it is now, though nothing changed, and the user
    /// told what became of that: a save that failed before is tried again so.
    pub fn save_configuration(&mut self) {
        self.with(true, Shared::save_configuration);
    }
}

/// The job of what the dialog says, or of what comes of it: only the running job
/// writes Core's records (`docs/porting/readme.md`, "Queue first").
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub enum Job {
    /// What it says.
    Said(FromDialog),
    /// The audio thread's answer about the device a keep named.
    DeviceAnswered {
        /// The request it answers.
        request: RequestNumber,
        /// Whether the device is the one in use.
        opened: bool,
    },
}

impl From<Job> for crate::features::Job {
    fn from(job: Job) -> Self {
        Self::Dialog(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        "settings dialog"
    }

    fn about(&self) -> About {
        About::NOTHING
    }

    fn run(self, cx: Cx) -> Running {
        Box::pin(async move {
            cx.with_turn(true, |shared, turn| {
                let trace = turn.borrow().trace();
                match self {
                    Self::Said(said) => shared.dialog_said(trace, said),
                    Self::DeviceAnswered { request, opened } => {
                        shared.device_answered(trace, request, opened);
                    }
                }
            });
            Ok(())
        })
    }
}
