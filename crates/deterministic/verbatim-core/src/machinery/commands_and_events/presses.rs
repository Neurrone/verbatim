//! A key press, from the hook or emulated: the command it comes to, or the keys
//! it sends on.

use verbatim_model::KeySeq;
use verbatim_model::stroke::SentTransition;
use verbatim_protocol::cause::{Began, Cause};
use verbatim_protocol::peer::PeerGeneration;

use super::commands::{self, Emulated, Refused, Resolved};
use super::job_kinds::Kind;
use super::keys::{HeldKey, KeySpeech, KeyState, Press, RELEASE_AFTER, Went};
use crate::machinery::jobs::failure::NeverSent;
use crate::machinery::jobs::order::Urgency;
use crate::machinery::jobs::queue::{Arrival, Awaiting};
use crate::machinery::jobs::tickets::{Timed, after};
use crate::machinery::processes::links::Life;
use crate::machinery::reducer::{Effect, PROBED_FOR, SILENT_FOR, Shared, Tell};

impl Shared {
    pub(in crate::machinery) fn pressed(&mut self, press: Press, resolved: Resolved) {
        self.core.queue.pressed(press.key, press.at);
        let reads = commands::say_all_reads(&self.core);
        self.core.keys.arrived(press.modifier, reads);
        // One trace for what the key queues, begun by the first job it
        // queues; a key that queues nothing begins none.
        let began = Began::Key(press.at);
        let mut cause = None;
        // The shell has cut speech already; say-all stops in turn.
        if press.speech == KeySpeech::Cancels {
            let cause = *cause.get_or_insert_with(|| self.begin_trace(began));
            let cut = Arrival {
                kind: Kind::Other,
                job: commands::Job::Cut.into(),
                awaits: Awaiting::Nothing,
                cause,
            };
            self.arrive_asking(Urgency::Now, cut);
        }
        let held = match press.goes.0 {
            Went::Held(stroke) => {
                let at = after(press.at, RELEASE_AFTER);
                let release = self.core.timers.at(at, Timed::Key(press.key));
                self.core.keys.hold(press.key, stroke, release);
                Some(HeldKey::new(press.key, self.core.timers.drops()))
            }
            Went::Now if !press.modifier => {
                self.core.keys.went(press.key);
                None
            }
            Went::Now | Went::NotNow => None,
        };
        // A key no job takes, if held, goes now.
        self.comes_to(resolved, held, (&mut cause, began));
        if let Some(gesture) = press.gesture {
            let trace = cause.as_ref().map(Cause::trace);
            self.effects
                .push(Effect::Tell(Tell::Gesture(trace, gesture)));
        }
    }

    /// Queues what a press came to, its command's job owning `held`, on the
    /// trace `cause` holds, or one begun as `began` if it holds none yet;
    /// says whether the key goes to the program, as NVDA's `executeGesture`
    /// raises `NoInputGestureAction` (`inputCore.py` 564 to 654).
    fn comes_to(
        &mut self,
        resolved: Resolved,
        held: Option<HeldKey>,
        (cause, began): (&mut Option<Cause>, Began),
    ) -> KeyGoes {
        match resolved {
            Resolved::Runs(job) => {
                let cause = *cause.get_or_insert_with(|| self.begin_trace(began));
                self.arrive(Arrival {
                    kind: Kind::Command,
                    job,
                    awaits: held.map_or(Awaiting::Nothing, Awaiting::Key),
                    cause,
                });
                KeyGoes::No
            }
            Resolved::Refused(Refused::Unbound) => {
                let cause = *cause.get_or_insert_with(|| self.begin_trace(began));
                let forget = Arrival {
                    kind: Kind::Other,
                    job: commands::Job::Forget.into(),
                    awaits: Awaiting::Nothing,
                    cause,
                };
                self.arrive_asking(Urgency::Now, forget);
                self.look_again(cause.trace());
                KeyGoes::Yes
            }
            Resolved::Refused(Refused::Passes) => KeyGoes::Yes,
            Resolved::Refused(Refused::Described) => KeyGoes::No,
        }
    }

    /// Runs `emulated`: what its gesture resolves to now is queued, or its
    /// chord pressed when no command takes it (`inputCore.py` 767 to 781).
    /// The key that ran it, if the hook held it, is consumed and never sent,
    /// as a script NVDA found consumes its gesture (`inputCore.py` 646 to
    /// 648); the chord takes its place.
    pub(in crate::machinery) fn emulate(
        &mut self,
        (key, cause): (Option<KeySeq>, Cause),
        emulated: &Emulated,
    ) -> Result<(), NeverSent> {
        // Its chord goes among the unsent keys, as a job's own key does: after
        // the keys held ahead of it.
        if let Some(key) = key {
            let ahead = self.core.keys.ahead_of(key);
            self.send_keys(ahead);
        }
        let consumed = key.map(|key| self.core.keys.consume(key));
        if consumed == Some(KeyState::Dropped) {
            return Err(NeverSent);
        }
        let resolved = commands::resolve(&self.core, emulated.gesture());
        let began = cause.began();
        if self.comes_to(resolved, None, (&mut Some(cause), began)) == KeyGoes::Yes {
            self.effects.push(Effect::Press(emulated.chord().clone()));
        }
        let sent = self.core.keys.ready();
        self.send_keys(sent);
        Ok(())
    }

    pub(in crate::machinery) fn send_keys(&mut self, sent: Vec<SentTransition>) {
        if !sent.is_empty() {
            self.effects.push(Effect::SendKeys(sent));
        }
    }

    /// Sends the held key `key`, whose job ended or whose time ran out.
    pub(in crate::machinery) fn let_go(&mut self, key: KeySeq) {
        let sent = self.core.keys.let_go(key);
        self.send_keys(sent);
    }

    /// Counts a message of `from`'s, which shows that it lives.
    pub(in crate::machinery) fn count(&mut self, from: PeerGeneration) {
        let silent = after(self.core.now, SILENT_FOR);
        let probed = after(self.core.now, PROBED_FOR);
        if let Some(linked) = self.core.links.linked(from) {
            linked.counted.count();
        }
        let Some(up) = self.core.links.up(from) else {
            return;
        };
        match &mut up.life {
            Life::Heard(due) => *due = self.core.timers.at(silent, Timed::Silent(from)),
            Life::Probed(ping) => {
                let due = self.core.timers.at(probed, Timed::Request(*ping));
                if let Some(out) = up.out.get_mut(ping) {
                    out.due = Some(due);
                }
            }
        }
    }
}

/// Whether a pressed or emulated key goes to the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyGoes {
    /// It does.
    Yes,
    /// It does not: a command took it, or input help described it.
    No,
}
