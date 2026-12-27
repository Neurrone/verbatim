//! Core's side of the settings dialog, whose messages are
//! [`verbatim_settings::dialog`]'s: what it shows, and what becomes of a change.
//!
//! A [`Keep`](How::Keep) is judged whole. With any problem nothing of it is taken
//! and it is answered at once; otherwise all of it is in the settings file in the
//! same step, and the answer comes with the saver's word ([`Input::Saved`]), which
//! names it, so Core keeps no list of those that wait. It is saved though it
//! changes nothing, so that one after a failed save tries again. It keeps every
//! try too, and waits for speech at none.
//!
//! A [`Try`](How::Try) is of the running synthesizer's own settings, and is
//! answered with speech's answer (`settings/speech.rs`); one with a problem has
//! nothing tried and is answered at once.
//!
//! A setting whose value has to be tried first is never written here, since the
//! file holds none that did not run (`docs/design/settings-owner.md`, "Apply, then
//! take and save"): the synthesizer, its own settings and the audio device.
//!
//! [`Input::Saved`]: crate::Input::Saved
// TODO(port): a keep of the synthesizer, with switching, and one of the audio
// device (docs/roadmap/gui.md). Until then each is refused. A keep of a setting that the
// hook's or the audio thread holds is saved, and that thread is not told yet, so no
// control may name one before its step.

use std::borrow::Cow;

use verbatim_model::TraceId;
use verbatim_model::synth::{SettingId, SettingValue, SynthId, ids};
use verbatim_protocol::peer::NonEmpty;
use verbatim_settings::Judge;
use verbatim_settings::dialog::{
    Change, ChangeNumber, Choice, FromDialog, How, Problem, SettingAt, Shown, ToDialog, Words,
};

use super::INSTALLED;
use super::speech::{SpeechSettings, put_speech};
use crate::machinery::cx::Cx;
use crate::machinery::queue::{Entry, Running};
use crate::machinery::reducer::{Decision, Effect, Shared};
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
        };
        let mut listed: Vec<SynthId> = INSTALLED.map(SynthId::new).into();
        for other in [&in_use, &self.settings.first_synthesizer()] {
            if !listed.contains(other) {
                listed.push(other.clone());
            }
        }
        let listed = listed.into_iter().map(choice).collect();
        Shown {
            values: self.settings.file().shown(&in_use.0),
            choices: vec![(SettingAt::synthesizer(), listed)],
            synthesizer,
        }
    }
}

/// A synthesizer in the list of them, by the name it is told of by elsewhere too.
fn choice(SynthId(value): SynthId) -> Choice {
    let label = match value.as_str() {
        ids::ESPEAK => Words::Message(Cow::Borrowed("synth-name-espeak")),
        ids::ONECORE => Words::Message(Cow::Borrowed("synth-name-onecore")),
        other => Words::Text(other.to_owned()),
    };
    Choice { value, label }
}

/// What is known of a change before the file's type judges it.
enum Sent {
    /// The file's type judges it.
    ToFile,
    /// The running synthesizer's setting can have the value.
    ToTry(SettingId, SettingValue),
    /// It can be neither tried nor kept now.
    Refused(Problem),
    /// Its setting is never sent so: each control sends a synthesizer's own as a
    /// try, and any other as a keep.
    Misrouted(Problem),
}

/// What `core` knows of `change`, sent as `how`.
fn sent(core: &crate::Core, change: &Change, how: How) -> Sent {
    let setting = || change.setting.clone();
    let waits = [SettingAt::synthesizer(), SettingAt::output_device()];
    match (change.setting.judge(), how) {
        (None, _) => Sent::Refused(Problem::NoSuchSetting(setting())),
        (Some(Judge::Synthesizer), How::Try) => match core.tried(change) {
            Ok((id, value)) => Sent::ToTry(id, value),
            Err(problem) => Sent::Refused(problem),
        },
        (Some(Judge::Synthesizer), How::Keep) | (Some(Judge::File), How::Try) => {
            Sent::Misrouted(Problem::NotAllowed(setting()))
        }
        (Some(Judge::File), How::Keep) if waits.contains(&change.setting) => {
            Sent::Refused(Problem::NotRunning(setting()))
        }
        (Some(Judge::File), How::Keep) => Sent::ToFile,
    }
}

impl Shared {
    /// Has the dialog told `told`.
    pub(super) fn tell_dialog(&mut self, told: ToDialog) {
        self.effects.push(Effect::Dialog(Box::new(told)));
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
                SpeechSettings::Runs(_) => {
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
        }
    }

    /// Judges and takes the change `number`.
    fn change(&mut self, trace: TraceId, number: ChangeNumber, changes: &[Change], how: How) {
        let mut problems = Vec::new();
        let mut judged = Vec::new();
        let mut tries = Vec::new();
        for change in changes {
            match sent(&self.core, change, how) {
                Sent::ToTry(id, value) => tries.push((id, value)),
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
                    self.core.settings.base.replace_file(file);
                    return self.save(Some(number));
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

    /// The saver's word on the write that `keeps` waited for: each is answered.
    pub(in crate::machinery) fn saved(&mut self, keeps: NonEmpty<ChangeNumber>, written: bool) {
        for number in Vec::from(keeps) {
            let problems = if written {
                Vec::new()
            } else {
                vec![Problem::NotSaved]
            };
            self.answer_dialog(number, problems);
        }
    }
}

/// The job of what the dialog says: only the running job writes Core's records
/// (`docs/porting/readme.md`, "Queue first").
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Job(pub(in crate::machinery) FromDialog);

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
                shared.dialog_said(trace, self.0);
            });
            Ok(())
        })
    }
}
