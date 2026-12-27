//! Starting a synthesizer: the first of a list that can, and the host of the
//! one that runs again. Either is given its settings once it is ready, and runs
//! once it has answered each.

use std::collections::VecDeque;
use std::time::Duration;

use verbatim_log::{self as log, Category};
use verbatim_model::synth::{SettingId, SettingValue, SynthId, SynthRequest, Unstarted, Wanted};
use verbatim_model::{LAST_SYNTH_START_LIMIT, SYNTHS_START_LIMIT};
use verbatim_protocol::peer::{RequestNumber, Time};

use super::super::messages::{
    Effect, HostDescription, HostNumber, ToCore, ToHost, ToHosts, ToPlane,
};
use super::super::non_empty::NonEmpty;
use super::super::{Step, after};
use super::changing::Held;
use super::{
    Applying, Attempt, Ending, Host, Owed, Owes, Read, Running, StartingLink, Synth, Up, value_of,
};

/// How long a host given up for time has to finish starting.
const FINISHING_LIMIT: Duration = Duration::from_mins(1);

/// How a host that was starting is let go of.
#[derive(Clone, Copy, Debug)]
pub(super) enum LetGo {
    /// It was never launched.
    Unlaunched,
    /// Its time passed.
    Late,
    /// It can be used no longer.
    Lost,
}

/// Logs which settings the next start of `synthesizer` goes without.
pub(super) fn left_out(synthesizer: &SynthId, lost: &[(SettingId, SettingValue)]) {
    let dropped: Vec<_> = lost.iter().map(|(id, _)| id).collect();
    log::warning!(
        Category::Synthesizers,
        synth = %synthesizer,
        ?dropped,
        "the synthesizer's next start goes without these settings"
    );
}

impl Step<'_> {
    /// Does what Core asks: a start once, before all else, and then changes of
    /// the synthesizer that runs.
    // TODO(port): another synthesizer than the one that runs, with the
    // settings dialog (docs/design/settings-owner.md).
    pub(in crate::reducer) fn apply(&mut self, request: RequestNumber, asked: SynthRequest) {
        match (&self.state.synth, asked) {
            (
                Synth::Unasked,
                SynthRequest::Start {
                    first,
                    fallbacks,
                    trim_leading_silence,
                },
            ) => {
                let shared = after(self.now, SYNTHS_START_LIMIT);
                let left = std::iter::once(first).chain(fallbacks).collect();
                self.try_next(request, left, Vec::new(), trim_leading_silence, shared);
            }
            (Synth::Running(running), SynthRequest::Change(only))
                if only.synthesizer == running.synthesizer =>
            {
                self.change(request, &only.settings);
            }
            (Synth::Unasked | Synth::Starting(_) | Synth::Running(_) | Synth::Failed, asked) => {
                log::defect!(
                    Category::Synthesizers,
                    ?asked,
                    "speech was asked for a synthesizer it cannot change to"
                );
            }
        }
    }

    /// Tries the next of `left`. All but the last share the time until
    /// `shared`; the last has a limit of its own, from now. With none left,
    /// there is no speech.
    fn try_next(
        &mut self,
        request: RequestNumber,
        mut left: VecDeque<Wanted>,
        mut tried: Vec<Unstarted>,
        trims: bool,
        shared: Time,
    ) {
        while let Some(trying) = left.pop_front() {
            let due = if left.is_empty() {
                after(self.now, LAST_SYNTH_START_LIMIT)
            } else {
                shared
            };
            if due > self.now {
                let link = StartingLink::Launching(self.launch(trying.synthesizer.clone()));
                self.state.synth = Synth::Starting(Attempt {
                    request,
                    trying,
                    left,
                    tried,
                    trims,
                    due,
                    link,
                });
                return;
            }
            tried.push(Unstarted {
                synthesizer: trying.synthesizer,
                step: "starting".to_owned(),
                why: "the time all but the last share had passed".to_owned(),
            });
        }
        self.state.synth = Synth::Failed;
        self.give(Effect::Core(ToCore::NoSpeech(tried)));
    }

    fn launch(&mut self, synthesizer: SynthId) -> HostNumber {
        let host = self.state.next_host;
        self.state.next_host = HostNumber(host.0.saturating_add(1));
        self.give(Effect::Hosts(ToHosts::Launch { host, synthesizer }));
        host
    }

    /// Starts the running synthesizer's host again, for something to say. It is
    /// given the values held once it is ready.
    pub(in crate::reducer) fn start_again(&mut self) {
        let Synth::Running(running) = &self.state.synth else {
            return;
        };
        let synthesizer = running.synthesizer.clone();
        log::warning!(
            Category::Synthesizers,
            synth = %synthesizer, "starting the synthesizer host again"
        );
        let link = StartingLink::Launching(self.launch(synthesizer));
        let due = after(self.now, LAST_SYNTH_START_LIMIT);
        if let Synth::Running(running) = &mut self.state.synth {
            running.host = Host::Restarting { due, link };
        }
    }

    /// Core's shell launched `host`: it owes its `Ready`. One given up
    /// meanwhile is read until it has started, and then let go of.
    pub(in crate::reducer) fn launched(&mut self, host: HostNumber) {
        match self.state.ending.get(&host) {
            Some(Ending::Finishing { .. }) => return self.give(Effect::ReadOn(host)),
            Some(Ending::Closing { .. } | Ending::Ended) => {
                self.give(Effect::Hosts(ToHosts::ClosePipe(host)));
                let why = "it was launched after it was given up";
                return self.give(Effect::Hosts(ToHosts::EndChild { host, why }));
            }
            None => {}
        }
        let now = self.now;
        if let Some(link) = self.state.synth.link_mut()
            && matches!(link, StartingLink::Launching(launching) if *launching == host)
        {
            *link = StartingLink::Awaiting(Up {
                host,
                read: Read::HeldBack,
                owes: Owes::Since {
                    first: now,
                    owed: NonEmpty::of(Owed::Ready),
                },
            });
        }
    }

    pub(in crate::reducer) fn launch_failed(&mut self, host: HostNumber, why: &str) {
        if self.state.ending.remove(&host).is_none() && self.state.synth.host() == Some(host) {
            self.start_failed(why, LetGo::Unlaunched);
        }
    }

    fn let_go(&mut self, link: &StartingLink, how: LetGo) {
        let host = link.host();
        match (link, how) {
            (_, LetGo::Unlaunched) => {}
            (StartingLink::Launching(_) | StartingLink::Awaiting(_), LetGo::Late) => {
                let due = after(self.now, FINISHING_LIMIT);
                self.state.ending.insert(host, Ending::Finishing { due });
            }
            (_, LetGo::Late | LetGo::Lost) => self.close_pipe(host),
        }
    }

    /// The host that was starting will not run.
    pub(super) fn start_failed(&mut self, why: &str, how: LetGo) {
        match std::mem::replace(&mut self.state.synth, Synth::Failed) {
            Synth::Starting(attempt) => self.give_up(attempt, why, how),
            Synth::Running(mut running) => {
                log::warning!(
                    Category::Synthesizers,
                    synth = %running.synthesizer,
                    why,
                    "the synthesizer's host did not start again"
                );
                let host = std::mem::replace(&mut running.host, Host::Gone);
                self.state.synth = Synth::Running(running);
                if let Host::Restarting { mut link, .. } = host {
                    let at = link.up_mut().and_then(|up| up.first_setting());
                    self.failed_at(at, Some(how), why);
                    self.let_go(&link, how);
                }
                // What it was started for ends, and the next utterance tries
                // again.
                let why = format!("the synthesizer host did not start again: {why}");
                match self.state.handed.back() {
                    Some(on) if on.rest.is_some() => {
                        self.fail(self.state.handed.len().saturating_sub(1), &why);
                    }
                    Some(_) | None => self.fail_front(&why),
                }
            }
            other @ (Synth::Unasked | Synth::Failed) => self.state.synth = other,
        }
    }

    /// Logs a start of `synthesizer` that failed for `why`, `at` a setting or
    /// before any, and tells the plane.
    pub(super) fn unstarted(
        &mut self,
        synthesizer: &SynthId,
        at: Option<&SettingId>,
        why: &str,
    ) -> Unstarted {
        let step = match at {
            Some(setting) => format!("applying the setting {setting}"),
            None => "starting".to_owned(),
        };
        let unstarted = Unstarted {
            synthesizer: synthesizer.clone(),
            step,
            why: why.to_owned(),
        };
        log::warning!(
            Category::Synthesizers,
            ?unstarted,
            "a synthesizer's start failed"
        );
        self.give(Effect::Plane(ToPlane::Unstarted(unstarted.clone())));
        unstarted
    }

    /// Gives up the synthesizer tried for the next. The last left, lost or
    /// too slow at a setting, is started again without that one and those after
    /// it: speech with default settings is better than none.
    fn give_up(&mut self, attempt: Attempt, why: &str, how: LetGo) {
        let Attempt {
            request,
            mut trying,
            left,
            mut tried,
            trims,
            due,
            link,
        } = attempt;
        let unanswered = link.unanswered();
        let at = unanswered.first().map(|(id, _)| id);
        tried.push(self.unstarted(&trying.synthesizer, at, why));
        self.let_go(&link, how);
        if !left.is_empty() || unanswered.is_empty() {
            return self.try_next(request, left, tried, trims, due);
        }
        trying.settings.retain(|held| !unanswered.contains(held));
        left_out(&trying.synthesizer, &unanswered);
        self.try_next(request, VecDeque::from([trying]), tried, trims, due);
    }

    /// The host started: it is given each setting wanted that it has, in its
    /// own order, which puts the voice first. A value out of a setting's
    /// range is left out, and the host keeps its own.
    pub(super) fn ready(&mut self, description: HostDescription) {
        self.answered();
        let wanted = match &self.state.synth {
            Synth::Starting(attempt) => attempt.trying.settings.clone(),
            Synth::Running(running) => running.values.values(),
            Synth::Unasked | Synth::Failed => return,
        };
        let mut given = Vec::new();
        for descriptor in &description.settings {
            let id = descriptor.id();
            let Some((id, value)) = wanted.iter().find(|(wanted, _)| wanted == id) else {
                continue;
            };
            match crate::host::validate(std::iter::once(descriptor), id, value) {
                Ok(()) => given.push((id.clone(), value.clone())),
                Err(why) => {
                    let runs = value_of(id, &description.values);
                    self.refused(id.clone(), why.to_string(), runs.as_ref());
                }
            }
        }
        let now = self.now;
        let Some(link) = self.state.synth.link_mut() else {
            return;
        };
        let host = link.host();
        let StartingLink::Awaiting(mut up) = std::mem::replace(link, StartingLink::Launching(host))
        else {
            return;
        };
        for (id, value) in &given {
            up.owe(Owed::Setting(id.clone(), value.clone()), now);
        }
        *link = StartingLink::Applying(Applying { up, description });
        for (id, value) in given {
            self.give(Effect::Host(host, ToHost::SetSetting { id, value }));
        }
        self.run_if_applied();
    }

    /// The synthesizer keeps its own value of `setting`, `runs`, for `why`.
    pub(super) fn refused(&mut self, setting: SettingId, why: String, runs: Option<&SettingValue>) {
        let synthesizer = match &self.state.synth {
            Synth::Starting(attempt) => attempt.trying.synthesizer.clone(),
            Synth::Running(running) => running.synthesizer.clone(),
            Synth::Unasked | Synth::Failed => return,
        };
        log::warning!(
            Category::Synthesizers,
            synth = %synthesizer,
            %setting,
            why,
            ?runs,
            "setting refused; keeping the synthesizer's own value"
        );
        self.give(Effect::Plane(ToPlane::SettingRefused {
            synthesizer,
            setting,
            why,
        }));
    }

    /// The host runs once it has answered every setting. It answers Core's
    /// request, that of the start or of a change since; a host started again
    /// with none to answer tells no one.
    pub(super) fn run_if_applied(&mut self) {
        let applied = matches!(
            self.state.synth.link_mut(),
            Some(StartingLink::Applying(Applying {
                up: Up {
                    owes: Owes::Nothing,
                    ..
                },
                ..
            }))
        );
        if !applied {
            return;
        }
        let (synthesizer, asked, trims, link, first) =
            match std::mem::replace(&mut self.state.synth, Synth::Failed) {
                Synth::Starting(attempt) => (
                    attempt.trying.synthesizer,
                    Some(attempt.request),
                    attempt.trims,
                    attempt.link,
                    true,
                ),
                Synth::Running(Running {
                    synthesizer,
                    asked,
                    trims,
                    host: Host::Restarting { link, .. },
                    ..
                }) => (synthesizer, asked, trims, link, false),
                other @ (Synth::Running(_) | Synth::Unasked | Synth::Failed) => {
                    self.state.synth = other;
                    return;
                }
            };
        let StartingLink::Applying(Applying { up, description }) = link else {
            return;
        };
        let HostDescription { settings, values } = description;
        log::info!(Category::Synthesizers, synth = %synthesizer, "synthesizer started");
        if first {
            // Before Core: a client may ask the plane once Core is ready.
            self.give(Effect::Plane(ToPlane::Synthesizer(synthesizer.clone())));
        }
        self.state.synth = Synth::Running(Running {
            synthesizer,
            settings,
            values: Held::told(values),
            trims,
            asked,
            host: Host::Up(up),
        });
        self.answer();
    }
}
