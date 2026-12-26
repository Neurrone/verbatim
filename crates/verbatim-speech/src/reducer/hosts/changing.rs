//! Settings changed while the synthesizer runs: what is asked is held as the
//! next host's, given to the host that runs, and answered once that owes no
//! setting.

use verbatim_model::synth::{RunningSynth, SettingId, SettingValue, Values};
use verbatim_protocol::peer::RequestNumber;

use super::super::Step;
use super::super::messages::{Effect, ToCore, ToHost};
use super::{Applying, Host, Owed, Running, StartingLink, Synth, Up, value_of};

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

/// Holds `value` as that of `id` among `values`.
fn hold(values: &mut Values, id: &SettingId, value: &SettingValue) {
    match values.iter_mut().find(|(of, _)| of == id) {
        Some((_, held)) => held.clone_from(value),
        None => values.push((id.clone(), value.clone())),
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
        let runs = value_of(id, &running.values);
        if runs.as_ref() == Some(value) {
            return;
        }
        if let Err(why) = crate::host::validate(&running.settings, id, value) {
            return self.refused(id.clone(), why.to_string(), runs.as_ref());
        }
        hold(&mut running.values, id, value);
        if let Some(up) = running.started() {
            up.owe(Owed::Setting(id.clone(), value.clone()), now);
            let host = up.host;
            let (id, value) = (id.clone(), value.clone());
            self.give(Effect::Host(host, ToHost::SetSetting { id, value }));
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
                values: running.values.clone(),
            };
            self.give(Effect::Core(ToCore::SpeechApplied { request, running }));
        }
    }
}
