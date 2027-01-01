//! Core's side of the settings dialog, whose messages are
//! [`verbatim_settings::dialog`]'s: what it shows, and what becomes of a change.
//!
//! A [`Keep`](FromDialog::Keep) is judged whole. With any problem nothing of it is taken
//! and it is answered at once; otherwise all of it is in the settings file in the
//! same step, and the answer comes with the saver's word ([`Posted::Saved`]), which
//! names it, so Core keeps no list of those that wait. It is saved though it
//! changes nothing, so that one after a failed save tries again. It keeps every
//! try too, and waits for speech at none.
//!
//! A [`Try`](FromDialog::Try) is answered with speech's answer (`settings/speech.rs`);
//! one with a problem has nothing tried and is answered at once.
//!
//! A [`ChooseSynthesizer`](FromDialog::ChooseSynthesizer) keeps no try, and waits for
//! speech: it is answered at once where another runs in its place, and by the saver's
//! word where the one chosen does.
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

use verbatim_model::synth::{RunningSynth, SynthId, SynthRequest, ids};
use verbatim_model::{Message, SegmentContent, TraceId};
use verbatim_protocol::peer::{NonEmpty, RequestNumber};
use verbatim_settings::Settings as SettingsFile;
use verbatim_settings::dialog::{
    Change, ChangeNumber, Choice, FromDialog, Notice, PageId, Problem, SaveOutcome, SavingCommand,
    SettingAt, Shown, ToDialog, WaitingKeep, Words,
};

use super::Settings;
use super::speech::{SpeechSettings, put_speech};
use crate::machinery::commands_and_events::message;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::queue::{Entry, Running};
use crate::machinery::reducer::started::About;
use crate::machinery::reducer::{Decision, Effect, Shared, ShellAct};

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

    /// Whether the user can choose `synthesizer` now.
    ///
    /// # Errors
    ///
    /// The problem, where none runs, so that one is being started already, or where
    /// it is not one of the list.
    fn can_choose(&self, synthesizer: &SynthId) -> Result<(), Problem> {
        let SpeechSettings::Runs(runs) = &self.reducer.speech_settings else {
            return Err(Problem::NotRunning(SettingAt::synthesizer()));
        };
        if synthesizers(&self.settings, runs.synthesizer()).contains(synthesizer) {
            Ok(())
        } else {
            Err(Problem::NotAllowed(SettingAt::synthesizer()))
        }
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
            FromDialog::Try {
                number,
                synthesizer,
                setting,
                value,
            } => match self.core.tried(&synthesizer, &setting, &value) {
                Ok(value) => self.try_speech(number, setting, value),
                Err(problem) => self.refuse_change(trace, number, vec![problem]),
            },
            FromDialog::Keep { number, changes } => self.keep(trace, number, &changes),
            FromDialog::ChooseSynthesizer {
                number,
                synthesizer,
            } => match self.core.can_choose(&synthesizer) {
                Ok(()) => self.choose_synthesizer(number, synthesizer),
                Err(problem) => self.refuse_change(trace, number, vec![problem]),
            },
            FromDialog::Cancel => self.cancel_tries(),
            FromDialog::SaveConfiguration => self.save_configuration(),
        }
    }

    /// Refuses the change `number` for these `problems`.
    pub(super) fn refuse_change(
        &mut self,
        trace: TraceId,
        number: ChangeNumber,
        problems: Vec<Problem>,
    ) {
        self.log_of(trace, Decision::ChangeRefused(number, problems.clone()));
        self.answer_dialog(number, problems);
    }

    /// Takes the keep `number` of `changes` whole, or none of it.
    fn keep(&mut self, trace: TraceId, number: ChangeNumber, changes: &[Change]) {
        let mut file = match self.core.settings.file().with(changes) {
            Ok(file) => file,
            Err(problems) => return self.refuse_change(trace, number, problems),
        };
        if let SpeechSettings::Runs(runs) = &mut self.core.reducer.speech_settings {
            let kept = runs.keep_tries();
            put_speech(&mut file, runs.synthesizer(), kept);
        }
        let output = self.core.take_output(&mut file, changes);
        self.replace_file(file);
        self.save_with_output(trace, number, output);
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
