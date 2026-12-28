//! Settings changed while the synthesizer runs. Core names every value it
//! wants, and each that differs is held as the next host's, given to the host
//! that runs, and answered once that owes no setting. Each value held says how
//! it has fared, by which a host's failure at it costs it. One given up is
//! remembered as left out, since Core may name it at every later change.

use std::collections::BTreeMap;

use verbatim_model::synth::{
    RunningSynth, Setting, SettingId, SettingValue, SynthId, Values, WholeSpeech,
};
use verbatim_protocol::peer::RequestNumber;
use verbatim_protocol::speech::{FromSpeech, SpeechAnswer};

use serde::{Deserialize, Serialize};
use verbatim_log::{self as log, Category};

use crate::driver::SynthError;

use super::super::Step;
use super::super::messages::{Effect, ToHost};
use super::starting::{LetGo, log_left_out};
use super::{Applying, Host, Owed, Running, StartingLink, Synth, Up, value_of};

/// The values the running synthesizer's next host is given: those its host
/// last told, with each asked of it since, less each that hosts failed at.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Held(Vec<HeldValue>);

#[derive(Debug, Serialize, Deserialize)]
struct HeldValue {
    id: SettingId,
    value: SettingValue,
    trial: Trial,
}

/// How a value held has fared with hosts.
#[derive(Debug, Serialize, Deserialize)]
enum Trial {
    /// A host told it, or took it.
    Ran,
    /// It was asked for, and no host has answered for it.
    New {
        /// The last value a host ran, which is held again if this is given up:
        /// none where that was given up too, so that the synthesizer's own is
        /// left.
        last: Option<SettingValue>,
        /// Whether one host died, hung or was too slow at it.
        failed: bool,
    },
}

/// The values not to be given again until another is asked for: for each
/// setting of each synthesizer at most one, the newest it was refused or a host
/// was given up at. It outlives the synthesizer's run, so a switch back to it
/// does not try the value anew.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(in crate::reducer) struct LeftOut(BTreeMap<SynthId, BTreeMap<SettingId, SettingValue>>);

impl LeftOut {
    pub(super) fn holds(&self, of: &SynthId, id: &SettingId, value: &SettingValue) -> bool {
        self.0.get(of).and_then(|values| values.get(id)) == Some(value)
    }

    pub(super) fn put(&mut self, of: &SynthId, id: SettingId, value: SettingValue) {
        self.0.entry(of.clone()).or_default().insert(id, value);
    }

    fn forget(&mut self, of: &SynthId, id: &SettingId) {
        if let Some(values) = self.0.get_mut(of) {
            values.remove(id);
        }
    }
}

impl Held {
    /// The values a host told.
    pub(super) fn told(values: Values) -> Self {
        let ran = |(id, value)| HeldValue {
            id,
            value,
            trial: Trial::Ran,
        };
        Self(values.into_iter().map(ran).collect())
    }

    pub(super) fn value_of(&self, id: &SettingId) -> Option<&SettingValue> {
        let held = self.0.iter().find(|held| held.id == *id);
        held.map(|held| &held.value)
    }

    fn take(&mut self, id: &SettingId) -> Option<HeldValue> {
        let place = self.0.iter().position(|held| held.id == *id)?;
        Some(self.0.remove(place))
    }

    fn hold(&mut self, id: &SettingId, value: &SettingValue, trial: Trial) {
        self.0.push(HeldValue {
            id: id.clone(),
            value: value.clone(),
            trial,
        });
    }

    /// Holds `value` as that asked of `id`. The last a host ran, asked for
    /// again before the answer to another, is no new one.
    fn ask(&mut self, id: &SettingId, value: &SettingValue) {
        let last = self.take(id).and_then(|held| match held.trial {
            Trial::Ran => Some(held.value),
            Trial::New { last, .. } => last,
        });
        let trial = if last.as_ref() == Some(value) {
            Trial::Ran
        } else {
            Trial::New {
                last,
                failed: false,
            }
        };
        self.hold(id, value, trial);
    }

    /// A host took `value` for `id`: the last that ran, though another has been
    /// asked for since.
    pub(super) fn ran(&mut self, id: &SettingId, value: &SettingValue) {
        let Some(held) = self.0.iter_mut().find(|held| held.id == *id) else {
            return;
        };
        if held.value == *value {
            held.trial = Trial::Ran;
        } else if let Trial::New { last, .. } = &mut held.trial {
            *last = Some(value.clone());
        }
    }

    /// Gives up the value held for `id`: the last a host ran is held again,
    /// and given back, if there is one.
    fn give_up(&mut self, id: &SettingId) -> Option<SettingValue> {
        let Trial::New { last, .. } = self.take(id)?.trial else {
            return None;
        };
        let last = last?;
        self.hold(id, &last, Trial::Ran);
        Some(last)
    }

    /// A host failed with `id` at `value` the first it owed, let go of as
    /// `how` says where it was starting: whether the value is to be left out.
    /// One that no host has answered for is at its second failure of
    /// any kind. One that has run is when a start is lost at it, and a start
    /// too slow costs it nothing, since a busy machine is no fault of it. One
    /// asked for since in its place is not touched.
    fn failed(&mut self, id: &SettingId, value: &SettingValue, how: Option<LetGo>) -> bool {
        let held = self.0.iter_mut().find(|held| held.id == *id);
        let Some(held) = held.filter(|held| held.value == *value) else {
            return false;
        };
        match &mut held.trial {
            Trial::New { failed, .. } => std::mem::replace(failed, true),
            Trial::Ran => matches!(how, Some(LetGo::Lost)),
        }
    }
}

impl Running {
    /// The value of its `own` setting its next host will have: the one held, or
    /// else that.
    fn will_have(&self, own: &Setting) -> SettingValue {
        let held = self.values.value_of(own.which()).cloned();
        held.unwrap_or_else(|| own.value())
    }

    /// It as Core is told of it, once its host owes no setting. A setting whose
    /// host told a value it cannot have, a defect of that synthesizer's, is left
    /// out.
    fn as_told(&self) -> RunningSynth {
        let settings = self.own.iter().filter_map(|own| {
            let told = own.clone().holding(&self.will_have(own));
            told.inspect_err(|why| {
                log::defect!(
                    Category::Synthesizers,
                    synth = %self.synthesizer,
                    why,
                    "a synthesizer has a setting at a value it cannot have; it is left out"
                );
            })
            .ok()
        });
        RunningSynth {
            synthesizer: self.synthesizer.clone(),
            settings: settings.collect(),
        }
    }

    /// Its host, once that has told its settings.
    fn started(&mut self) -> Option<&mut Up> {
        match &mut self.host {
            Host::Up(up)
            | Host::Restarting {
                link: StartingLink::Applying(Applying { up, .. }),
                ..
            } => Some(up),
            Host::Gone
            | Host::Restarting {
                link: StartingLink::Launching(_) | StartingLink::Awaiting(_),
                ..
            } => None,
        }
    }

    /// Whether its host is up and has a setting to answer.
    pub(super) fn owes_a_setting(&self) -> bool {
        let Host::Up(up) = &self.host else {
            return false;
        };
        up.owed().any(|owed| matches!(owed, Owed::Setting(..)))
    }
}

impl Step<'_> {
    /// Has the running synthesizer take each of its settings that differs from
    /// `named`, or from its own value where that does not name it, in its own
    /// order, voice first, as NVDA's `loadSettings` does
    /// (`nvda/source/synthDriverHandler.py` 386 to 415). The answer is to
    /// `request`, which takes the place of one not yet answered.
    pub(super) fn change(&mut self, request: RequestNumber, named: &Values, whole: WholeSpeech) {
        let Synth::Running(running) = &mut self.state.synth else {
            return;
        };
        running.asked = Some(request);
        running.whole = whole;
        for own in running.own.clone() {
            let value = value_of(own.which(), named).unwrap_or_else(|| own.value());
            self.change_one(&own, &value);
        }
        self.answer();
    }

    /// Holds `value`, unless the setting has it already or it was left out, and
    /// gives it to the host.
    fn change_one(&mut self, own: &Setting, value: &SettingValue) {
        let id = own.which();
        let Synth::Running(running) = &mut self.state.synth else {
            return;
        };
        let has = running.will_have(own);
        let left_out = &mut self.state.left_out;
        if has == *value || left_out.holds(&running.synthesizer, id, value) {
            return;
        }
        if let Err(why) = own.clone().holding(value) {
            left_out.put(&running.synthesizer, id.clone(), value.clone());
            let why = SynthError::Setting(why).to_string();
            return self.refused(id.clone(), why, Some(&has));
        }
        left_out.forget(&running.synthesizer, id);
        running.values.ask(id, value);
        self.give_setting(id, value);
    }

    /// Gives the running synthesizer's host `value`. One that has not told its
    /// settings yet is given all that is held once it does, and none is started
    /// for it: the words that follow do that.
    pub(super) fn give_setting(&mut self, id: &SettingId, value: &SettingValue) {
        let now = self.now;
        if let Synth::Running(running) = &mut self.state.synth
            && let Some(up) = running.started()
        {
            up.owe(Owed::Setting(id.clone(), value.clone()), now);
            let host = up.host;
            let (id, value) = (id.clone(), value.clone());
            self.give(Effect::Host(host, ToHost::SetSetting { id, value }));
        }
    }

    /// Remembers `value` as left out, if it is still the one wanted of `id`.
    /// The last value a host ran is held in its place, and given back.
    pub(super) fn leave_out(
        &mut self,
        id: &SettingId,
        value: &SettingValue,
    ) -> Option<SettingValue> {
        let (synthesizer, last) = match &mut self.state.synth {
            Synth::Starting(attempt) => (&attempt.trying.synthesizer, None),
            Synth::Running(running) if running.values.value_of(id) == Some(value) => {
                (&running.synthesizer, running.values.give_up(id))
            }
            Synth::Running(_) | Synth::Unasked | Synth::Failed => return None,
        };
        let left_out = &mut self.state.left_out;
        left_out.put(synthesizer, id.clone(), value.clone());
        last
    }

    /// The running synthesizer's host failed for `why` with `at` the first
    /// setting it owed, if its first was one, and was let go of as `how` says
    /// where it was starting.
    pub(super) fn failed_at(
        &mut self,
        at: Option<(SettingId, SettingValue)>,
        how: Option<LetGo>,
        why: &str,
    ) {
        let (Synth::Running(running), Some((id, value))) = (&mut self.state.synth, at) else {
            return;
        };
        if running.values.failed(&id, &value, how) {
            let synthesizer = running.synthesizer.clone();
            self.unstarted(&synthesizer, Some(&id), why);
            self.leave_out(&id, &value);
            log_left_out(&synthesizer, &[(id, value)]);
        }
    }

    /// Answers Core's request, if one waits, once the host that runs owes no
    /// setting.
    pub(super) fn answer(&mut self) {
        let Synth::Running(running) = &mut self.state.synth else {
            return;
        };
        if !matches!(running.host, Host::Up(_)) || running.owes_a_setting() {
            return;
        }
        if let Some(request) = running.asked.take() {
            let running = running.as_told();
            let answer = SpeechAnswer::SpeechApplied { request, running };
            self.give(Effect::Core(FromSpeech::Answer(answer)));
        }
    }
}
