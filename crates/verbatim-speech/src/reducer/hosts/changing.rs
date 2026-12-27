//! Settings changed while the synthesizer runs: what is asked is held as the
//! next host's, given to the host that runs, and answered once that owes no
//! setting. Each value held says how it has fared, by which a host's failure
//! at it costs it.

use verbatim_model::synth::{RunningSynth, SettingId, SettingValue, Values};
use verbatim_protocol::peer::RequestNumber;

use serde::{Deserialize, Serialize};

use super::super::Step;
use super::super::messages::{Effect, ToCore, ToHost};
use super::starting::{LetGo, left_out};
use super::{Applying, Host, Owed, Running, StartingLink, Synth, Up};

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
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum Trial {
    /// A host told it, or answered for it.
    Ran,
    /// It was asked for, and no host has answered for it or failed at it.
    Untried,
    /// One host died, hung or was too slow at it, and none has answered for
    /// it.
    FailedOnce,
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

    pub(super) fn values(&self) -> Values {
        let pair = |held: &HeldValue| (held.id.clone(), held.value.clone());
        self.0.iter().map(pair).collect()
    }

    fn value_of(&self, id: &SettingId) -> Option<&SettingValue> {
        let held = self.0.iter().find(|held| held.id == *id);
        held.map(|held| &held.value)
    }

    /// Holds `value` as that asked of `id`.
    fn ask(&mut self, id: &SettingId, value: &SettingValue) {
        self.0.retain(|held| held.id != *id);
        self.0.push(HeldValue {
            id: id.clone(),
            value: value.clone(),
            trial: Trial::Untried,
        });
    }

    /// A host answered for `id` given `value`, whether it took it or not.
    pub(super) fn answered(&mut self, id: &SettingId, value: &SettingValue) {
        if let Some(held) = self.0.iter_mut().find(|held| held.is(id, value)) {
            held.trial = Trial::Ran;
        }
    }

    /// A host failed with `id` at `value` the first it owed, let go of as
    /// `how` says where it was starting: whether the value is left out from
    /// now on. One that no host has answered for is at its second failure of
    /// any kind. One that has run is when a start is lost at it, and a start
    /// too slow costs it nothing, since a busy machine is no fault of it. One
    /// asked for since in its place is not touched.
    fn failed(&mut self, id: &SettingId, value: &SettingValue, how: Option<LetGo>) -> bool {
        let Some(place) = self.0.iter().position(|held| held.is(id, value)) else {
            return false;
        };
        let held = self.0.remove(place);
        let trial = match (held.trial, how) {
            (Trial::FailedOnce, _) | (Trial::Ran, Some(LetGo::Lost)) => return true,
            (Trial::Untried, _) => Trial::FailedOnce,
            (Trial::Ran, Some(LetGo::Late | LetGo::Unlaunched) | None) => Trial::Ran,
        };
        self.0.insert(place, HeldValue { trial, ..held });
        false
    }
}

impl HeldValue {
    fn is(&self, id: &SettingId, value: &SettingValue) -> bool {
        self.id == *id && self.value == *value
    }
}

impl Running {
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
    /// Has the running synthesizer take each of `settings`, for `request`,
    /// which takes the place of one not yet answered.
    pub(super) fn change(&mut self, request: RequestNumber, settings: &Values) {
        for (id, value) in settings {
            self.change_one(id, value);
        }
        if let Synth::Running(running) = &mut self.state.synth {
            running.asked = Some(request);
        }
        self.answer();
    }

    /// Holds `value`, unless `id` has it already, and gives it to the host. One
    /// that has not told its settings yet is given all that is held once it
    /// does, and none is started for it: the words that follow do that.
    fn change_one(&mut self, id: &SettingId, value: &SettingValue) {
        let now = self.now;
        let Synth::Running(running) = &mut self.state.synth else {
            return;
        };
        let runs = running.values.value_of(id).cloned();
        if runs.as_ref() == Some(value) {
            return;
        }
        if let Err(why) = crate::host::validate(&running.settings, id, value) {
            return self.refused(id.clone(), why.to_string(), runs.as_ref());
        }
        running.values.ask(id, value);
        if let Some(up) = running.started() {
            up.owe(Owed::Setting(id.clone(), value.clone()), now);
            let host = up.host;
            let (id, value) = (id.clone(), value.clone());
            self.give(Effect::Host(host, ToHost::SetSetting { id, value }));
        }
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
            left_out(&synthesizer, &[(id, value)]);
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
            let running = RunningSynth {
                synthesizer: running.synthesizer.clone(),
                settings: running.settings.clone(),
                values: running.values.values(),
            };
            self.give(Effect::Core(ToCore::SpeechApplied { request, running }));
        }
    }
}
